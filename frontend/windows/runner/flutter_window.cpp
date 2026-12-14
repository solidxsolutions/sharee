#include "flutter_window.h"

#include <dwmapi.h>
#include <shellapi.h>

#include <optional>
#include <windowsx.h>

#include "flutter/generated_plugin_registrant.h"
#include "flutter/method_channel.h"
#include "flutter/standard_method_codec.h"

#pragma comment(lib, "dwmapi.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "comctl32.lib")

#include <commctrl.h>

namespace {

// Files are dropped on the Flutter view, which fills the window: pass them on.
LRESULT CALLBACK ViewProc(HWND hwnd, UINT message, WPARAM wparam, LPARAM lparam,
                          UINT_PTR id, DWORD_PTR) {
  if (message == WM_NCHITTEST) {
    // The view fills the whole window (the native title bar is removed), so
    // let the outer resize band fall through to the top-level window, which
    // owns the resize cursors.
    const LONG border_x = ::GetSystemMetrics(SM_CXSIZEFRAME) +
                          ::GetSystemMetrics(SM_CXPADDEDBORDER);
    const LONG border_y = ::GetSystemMetrics(SM_CYSIZEFRAME) +
                          ::GetSystemMetrics(SM_CXPADDEDBORDER);
    POINT pt = {GET_X_LPARAM(lparam), GET_Y_LPARAM(lparam)};
    RECT rc;
    ::GetWindowRect(hwnd, &rc);
    const bool edge = pt.x < rc.left + border_x || pt.x >= rc.right - border_x ||
                      pt.y < rc.top + border_y || pt.y >= rc.bottom - border_y;
    if (edge && !::IsZoomed(::GetAncestor(hwnd, GA_ROOT))) {
      return HTTRANSPARENT;
    }
  }
  if (message == WM_DROPFILES) {
    return ::SendMessage(::GetAncestor(hwnd, GA_ROOT), message, wparam, lparam);
  }
  if (message == WM_NCDESTROY) {
    ::RemoveWindowSubclass(hwnd, ViewProc, id);
  }
  return ::DefSubclassProc(hwnd, message, wparam, lparam);
}

std::string Utf8(const std::wstring& text) {
  if (text.empty()) {
    return std::string();
  }
  const int size = ::WideCharToMultiByte(CP_UTF8, 0, text.data(),
                                         static_cast<int>(text.size()), nullptr,
                                         0, nullptr, nullptr);
  std::string out(size, 0);
  ::WideCharToMultiByte(CP_UTF8, 0, text.data(), static_cast<int>(text.size()),
                        out.data(), size, nullptr, nullptr);
  return out;
}

}  // namespace

FlutterWindow::FlutterWindow(const flutter::DartProject& project)
    : project_(project) {}

FlutterWindow::~FlutterWindow() {}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  // Ensure that basic setup of the controller was successful.
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  RegisterAppChannels(flutter_controller_->engine());
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  // Accept files dragged from Explorer.
  HWND view = flutter_controller_->view()->GetNativeWindow();
  ::DragAcceptFiles(GetHandle(), TRUE);
  ::DragAcceptFiles(view, TRUE);
  ::SetWindowSubclass(view, ViewProc, 1, 0);

  flutter_controller_->engine()->SetNextFrameCallback([&]() {
    this->Show();
  });

  // Flutter can complete the first frame before the "show window" callback is
  // registered. The following call ensures a frame is pending to ensure the
  // window is shown. It is a no-op if the first frame hasn't completed yet.
  flutter_controller_->ForceRedraw();

  return true;
}

// Small platform channel so the Dart side can keep the native window frame
// (title bar) in sync with the app appearance.
void FlutterWindow::RegisterAppChannels(flutter::FlutterEngine* engine) {
  window_channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
      engine->messenger(), "sharee/window",
      &flutter::StandardMethodCodec::GetInstance());

  window_channel_->SetMethodCallHandler(
      [window = this](
          const flutter::MethodCall<flutter::EncodableValue>& call,
          std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
              result) {
        if (call.method_name() == "setDarkTitleBar") {
          const flutter::EncodableValue* args = call.arguments();
          bool dark = false;
          if (args) {
            if (const auto* as_bool = std::get_if<bool>(args)) {
              dark = *as_bool;
            }
          }
          // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Windows 10 20H1+/Windows 11).
          BOOL attribute = dark ? TRUE : FALSE;
          DwmSetWindowAttribute(window->GetHandle(), 20, &attribute,
                                sizeof(attribute));
          // macOS-style hairline around the frame (DWMWA_BORDER_COLOR = 34,
          // Windows 11): a faint light rim on dark windows, a soft gray one
          // on light windows. Ignored on Windows 10.
          const COLORREF border =
              dark ? RGB(0x53, 0x58, 0x63) : RGB(0xD9, 0xDC, 0xE3);
          DwmSetWindowAttribute(window->GetHandle(), 34, &border,
                                sizeof(border));
          result->Success();
          return;
        }
        if (call.method_name() == "bringToFront") {
          window->BringToFront();
          result->Success();
          return;
        }
        if (call.method_name() == "startDrag") {
          // Hand the drag to the system exactly like a native title-bar
          // drag: Aero snap, drag-to-top maximize and shake keep working.
          ::ReleaseCapture();
          POINT cursor;
          ::GetCursorPos(&cursor);
          const LPARAM position = MAKELPARAM(cursor.x, cursor.y);
          ::SendMessage(window->GetHandle(), WM_NCLBUTTONDOWN, HTCAPTION,
                        position);
          result->Success();
          return;
        }
        if (call.method_name() == "toggleZoom") {
          // The green traffic light: maximize (macOS calls it zoom) or
          // restore, through the system so animations match.
          ::SendMessage(window->GetHandle(), WM_NCLBUTTONDBLCLK, HTCAPTION, 0);
          result->Success();
          return;
        }
        if (call.method_name() == "minimize") {
          ::ShowWindow(window->GetHandle(), SW_MINIMIZE);
          result->Success();
          return;
        }
        if (call.method_name() == "close") {
          // Same path as the old native close button.
          ::PostMessage(window->GetHandle(), WM_CLOSE, 0, 0);
          result->Success();
          return;
        }
        if (call.method_name() == "isZoomed") {
          result->Success(flutter::EncodableValue(
              ::IsZoomed(window->GetHandle()) != 0));
          return;
        }
        result->NotImplemented();
      });
}

void FlutterWindow::BringToFront() {
  HWND hwnd = GetHandle();
  if (::IsIconic(hwnd)) {
    ::ShowWindow(hwnd, SW_RESTORE);
  } else {
    ::ShowWindow(hwnd, SW_SHOW);
  }
  ::SetForegroundWindow(hwnd);
}

void FlutterWindow::OnFilesDropped(HDROP drop) {
  flutter::EncodableList paths;
  const UINT count = ::DragQueryFileW(drop, 0xFFFFFFFF, nullptr, 0);
  for (UINT i = 0; i < count; i++) {
    std::wstring path(::DragQueryFileW(drop, i, nullptr, 0), L'\0');
    ::DragQueryFileW(drop, i, path.data(), static_cast<UINT>(path.size()) + 1);
    paths.push_back(flutter::EncodableValue(Utf8(path)));
  }
  ::DragFinish(drop);
  if (window_channel_ && !paths.empty()) {
    window_channel_->InvokeMethod(
        "filesDropped", std::make_unique<flutter::EncodableValue>(paths));
  }
  ::SetForegroundWindow(GetHandle());
}

void FlutterWindow::OnDestroy() {
  window_channel_ = nullptr;
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  if (message == WM_SIZE && window_channel_) {
    // Tell the Dart chrome when the window zooms in and out, so the green
    // traffic light and the layout can follow.
    const bool zoomed = wparam == SIZE_MAXIMIZED;
    if (zoomed != zoomed_) {
      zoomed_ = zoomed;
      window_channel_->InvokeMethod(
          "windowZoomed", std::make_unique<flutter::EncodableValue>(zoomed));
    }
  }

  if (message == WM_DROPFILES) {
    OnFilesDropped(reinterpret_cast<HDROP>(wparam));
    return 0;
  }

  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
