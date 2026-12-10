//! Native Windows dialogs and the clipboard, run off the async runtime threads.

use std::path::PathBuf;

use anyhow::Result;

pub use imp::*;

#[cfg(windows)]
mod imp {
    use super::*;

    /// Test/CI hook: with `SHAREE_DAEMON_DIALOG_MODE=cancel` the native pickers report a
    /// cancel immediately instead of opening a window (lets automated bridge tests exercise
    /// the cancelled paths). Never set in normal use.
    fn fake_cancel() -> bool {
        std::env::var("SHAREE_DAEMON_DIALOG_MODE")
            .map(|v| v.eq_ignore_ascii_case("cancel"))
            .unwrap_or(false)
    }

    /// Native file/folder picker for `dialog.pick_files` / `dialog.pick_folder`.
    /// Returns an empty list when the user cancels. Runs in `spawn_blocking` with COM
    /// initialised (rfd drives the Windows `IFileOpenDialog` COM API).
    pub async fn pick_files(folders: bool, multiple: bool, title: &str) -> Vec<PathBuf> {
        if fake_cancel() {
            return Vec::new();
        }
        let title = title.to_string();
        tokio::task::spawn_blocking(move || {
            crate::platform::init_com();
            let dialog = rfd::FileDialog::new().set_title(title);
            if folders {
                dialog.pick_folder().into_iter().collect()
            } else if multiple {
                dialog.pick_files().unwrap_or_default()
            } else {
                dialog.pick_file().into_iter().collect()
            }
        })
        .await
        .unwrap_or_default()
    }

    /// Native folder picker; `start` is the initially selected folder.
    pub async fn pick_folder(title: &str, start: Option<PathBuf>) -> Option<PathBuf> {
        if fake_cancel() {
            return None;
        }
        let title = title.to_string();
        tokio::task::spawn_blocking(move || {
            crate::platform::init_com();
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if let Some(dir) = start {
                dialog = dialog.set_directory(dir);
            }
            dialog.pick_folder()
        })
        .await
        .unwrap_or(None)
    }

    /// Copies text to the Windows clipboard (`copy_text`, and received-text auto-copy).
    pub fn copy_text(text: &str) -> Result<()> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| anyhow::anyhow!("clipboard unavailable: {e}"))?;
        clipboard
            .set_text(text.to_string())
            .map_err(|e| anyhow::anyhow!("could not copy: {e}"))
    }
}

/// On Android the app itself shows the pickers (they belong to its window).
#[cfg(target_os = "android")]
mod imp {
    use super::*;

    pub async fn pick_files(_folders: bool, _multiple: bool, _title: &str) -> Vec<PathBuf> {
        Vec::new()
    }

    pub async fn pick_folder(_title: &str, _start: Option<PathBuf>) -> Option<PathBuf> {
        None
    }

    pub fn copy_text(text: &str) -> Result<()> {
        crate::platform::copy_text(text);
        Ok(())
    }
}
