use std::path::{Path, PathBuf};
use std::process::Command;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const ENGINE_EXE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sharee-engine.exe.lz4"));
const CLI_EXE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sharee-cli.exe.lz4"));
const UI_TREE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ui.tree.lz4"));
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sharee";
const UNINSTALLER: &str = "Uninstall Sharee.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const MB_OK: u32 = 0x0;
const MB_OKCANCEL: u32 = 0x1;
const MB_YESNO: u32 = 0x4;
const MB_ICONERROR: u32 = 0x10;
const MB_ICONQUESTION: u32 = 0x20;
const MB_ICONINFO: u32 = 0x40;
const IDOK: i32 = 1;
const IDYES: i32 = 6;

fn message(text: &str, flags: u32) -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;
    let (t, c) = (wide(text), wide("Sharee Setup"));
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), flags) }
}

fn install_dir() -> PathBuf {
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join(r"Programs\Sharee")
}

fn shortcut_path() -> PathBuf {
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default())
        .join(r"Microsoft\Windows\Start Menu\Programs\Sharee.lnk")
}

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).map(|a| a.to_lowercase()).collect();
    let silent = args.iter().any(|a| a == "/s" || a == "--silent");
    // For scripted installs/tests: leave the firewall alone (no admin prompt).
    let firewall = !args.iter().any(|a| a == "--no-firewall");
    let me = std::env::current_exe().unwrap_or_default();
    let named_uninstall = me
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase().starts_with("uninstall"))
        .unwrap_or(false);
    let result = if named_uninstall || args.iter().any(|a| a == "--uninstall" || a == "/u") {
        uninstall(silent, firewall)
    } else {
        install(silent, firewall, &me)
    };
    if let Err(e) = result {
        if !silent {
            message(&format!("Something went wrong:\n\n{e}"), MB_OK | MB_ICONERROR);
        }
        std::process::exit(1);
    }
}

fn stop_sharee() {
    // "sharee.exe" is the legacy Slint app of older installs: stop it so an update
    // can replace its files.
    for name in ["sharee-engine.exe", "sharee-cli.exe", "sharee_ui.exe", "sharee.exe"] {
        let _ = Command::new("taskkill")
            .args(["/IM", name, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    std::thread::sleep(std::time::Duration::from_millis(600));
}

use std::os::windows::process::CommandExt;

/// Writes a file, retrying briefly (a just-stopped process may still hold it).
fn write_retry(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut last = None;
    for _ in 0..20 {
        match std::fs::write(path, bytes) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err(last.unwrap())
}

/// Runs cmd.exe elevated (one UAC prompt) and waits for it.
fn run_elevated(commands: &[String]) -> bool {
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let params = wide(&format!("/c {}", commands.join(" & ")));
    let verb = wide("runas");
    let file = wide("cmd.exe");
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_HIDE;
    unsafe {
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return false;
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        windows_sys::Win32::Foundation::CloseHandle(info.hProcess);
        true
    }
}

fn firewall_commands(dir: &Path) -> Vec<String> {
    let mut v = sharee_platform_win::firewall::fix_commands(&dir.join("sharee-engine.exe"));
    // Drop any rule an older install made for the legacy app.
    v.push(format!(
        r#"netsh advfirewall firewall delete rule name=all program="{}""#,
        dir.join("sharee.exe").display()
    ));
    let cli = dir.join("sharee-cli.exe").display().to_string();
    v.push(format!(r#"netsh advfirewall firewall delete rule name=all program="{cli}""#));
    v.push(format!(r#"netsh advfirewall firewall add rule name="Sharee CLI (TCP-In)" dir=in action=allow program="{cli}" protocol=TCP remoteip=LocalSubnet profile=any"#));
    v.push(format!(r#"netsh advfirewall firewall add rule name="Sharee CLI (UDP-In)" dir=in action=allow program="{cli}" protocol=UDP remoteip=LocalSubnet profile=any"#));
    v
}

fn create_shortcut(target: &Path, lnk: &Path) -> std::io::Result<()> {
    let ps = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}'); $s.TargetPath='{}'; $s.WorkingDirectory='{}'; $s.Description='Sharee - nearby file sharing'; $s.Save()",
        lnk.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''"),
        target.parent().unwrap_or(Path::new("")).display().to_string().replace('\'', "''"),
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(String::from_utf8_lossy(&out.stderr).into_owned()));
    }
    Ok(())
}

fn install(silent: bool, firewall: bool, me: &Path) -> Result<(), String> {
    if ENGINE_EXE.is_empty() || UI_TREE.is_empty() {
        return Err("This installer was built without the Sharee program or UI inside. Build it with scripts\\build-installer.ps1.".into());
    }
    let dir = install_dir();
    let upgrading = dir.join("sharee-engine.exe").exists() || dir.join("sharee.exe").exists();
    if !silent {
        let text = if upgrading {
            format!("Update Sharee to version {VERSION}?\n\nYour settings and history are kept.")
        } else {
            format!(
                "Install Sharee {VERSION}?\n\nSharee shares files with nearby PCs over Wi-Fi, Ethernet and Bluetooth.\n\n\
                 It is installed for you only in:\n{}\n\nWindows will ask once to allow Sharee through the firewall on your local network.",
                dir.display()
            )
        };
        if message(&text, MB_OKCANCEL | MB_ICONQUESTION) != IDOK {
            return Ok(());
        }
    }

    stop_sharee();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let unpack = |packed: &[u8], name: &str| -> Result<u64, String> {
        let bytes = lz4_flex::decompress_size_prepended(packed).map_err(|e| format!("Installer is damaged ({name}): {e}"))?;
        write_retry(&dir.join(name), &bytes).map_err(|e| format!("Could not write {name}: {e}"))?;
        Ok(bytes.len() as u64)
    };
    let mut size = unpack(ENGINE_EXE, "sharee-engine.exe")?;
    if !CLI_EXE.is_empty() {
        size += unpack(CLI_EXE, "sharee-cli.exe")?;
    }
    // The Flutter UI: exe, DLLs and data/, written straight into the install folder.
    let tree = lz4_flex::decompress_size_prepended(UI_TREE)
        .map_err(|e| format!("Installer is damaged (UI): {e}"))
        .and_then(|blob| crate::payload::unpack_tree(&blob).map_err(|e| format!("Installer is damaged (UI): {e}")))?;
    for entry in &tree {
        let dest = dir.join(entry.path.replace('/', r"\"));
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
        }
        write_retry(&dest, &entry.bytes).map_err(|e| format!("Could not write {}: {e}", dest.display()))?;
        size += entry.bytes.len() as u64;
    }
    // The installer doubles as the uninstaller.
    let uninstaller = dir.join(UNINSTALLER);
    if me != uninstaller {
        let _ = std::fs::copy(me, &uninstaller);
    }
    // Remove what older (script-based) installs may have left.
    let _ = std::fs::remove_file(dir.join("install.ps1"));

    let app = dir.join("sharee_ui.exe");
    if let Err(e) = create_shortcut(&app, &shortcut_path()) {
        eprintln!("shortcut: {e}");
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (k, _) = hkcu
        .create_subkey(UNINSTALL_KEY)
        .map_err(|e| format!("Could not register the app: {e}"))?;
    let un = format!("\"{}\" --uninstall", uninstaller.display());
    let _ = k.set_value("DisplayName", &"Sharee");
    let _ = k.set_value("DisplayVersion", &VERSION);
    let _ = k.set_value("Publisher", &"Sharee");
    let _ = k.set_value("DisplayIcon", &format!("{},0", app.display()));
    let _ = k.set_value("InstallLocation", &dir.display().to_string());
    let _ = k.set_value("UninstallString", &un);
    let _ = k.set_value("QuietUninstallString", &format!("{un} /S"));
    let _ = k.set_value("EstimatedSize", &((size / 1024) as u32));
    let _ = k.set_value("NoModify", &1u32);
    let _ = k.set_value("NoRepair", &1u32);

    let firewall_ok = firewall && run_elevated(&firewall_commands(&dir));

    // The window starts the engine (tray icon) itself.
    let _ = Command::new(&app).current_dir(&dir).spawn();
    if !silent {
        let mut text = String::from("Sharee is installed and running — the Sharee window is open, and there is a shortcut in the Start menu.");
        if !firewall_ok {
            text.push_str("\n\nThe firewall was not changed. If other PCs cannot find this one, open Sharee › Settings › Security › Firewall › Fix.");
        }
        message(&text, MB_OK | MB_ICONINFO);
    }
    Ok(())
}

fn uninstall(silent: bool, firewall: bool) -> Result<(), String> {
    let dir = install_dir();
    if !silent
        && message(
            "Remove Sharee from this PC?\n\nYour settings and history in %APPDATA%\\Sharee are kept.",
            MB_YESNO | MB_ICONQUESTION,
        ) != IDYES
    {
        return Ok(());
    }
    stop_sharee();
    let mut cmds = vec![];
    for exe in ["sharee-engine.exe", "sharee-cli.exe", "sharee.exe"] {
        cmds.push(format!(r#"netsh advfirewall firewall delete rule name=all program="{}""#, dir.join(exe).display()));
    }
    if firewall {
        run_elevated(&cmds);
    }

    sharee_platform_win::shell::unregister_context_menu();
    let _ = sharee_platform_win::autostart::set(false);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\AppUserModelId\{}", sharee_platform_win::toast::AUMID));
    let _ = hkcu.delete_subkey_all(UNINSTALL_KEY);
    let _ = std::fs::remove_file(shortcut_path());
    for f in ["sharee-engine.exe", "sharee-cli.exe", "sharee.exe"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    // This program may be running from the install folder: remove it once we exit.
    // Windows keeps a just-exited program locked for a moment (and antivirus may be
    // looking at it), so retry for up to ~15 s.
    let d = dir.display();
    let script = format!(
        "for /L %i in (1,1,15) do @(ping -n 2 127.0.0.1 >nul & if exist \"{d}\" rmdir /s /q \"{d}\")"
    );
    // `raw_arg`: cmd.exe has its own quoting rules, so pass the line through untouched.
    let _ = Command::new("cmd")
        .arg("/c")
        .raw_arg(&script)
        .creation_flags(CREATE_NO_WINDOW)
        .current_dir(std::env::temp_dir())
        .spawn();
    if !silent {
        message("Sharee was removed.", MB_OK | MB_ICONINFO);
    }
    Ok(())
}
