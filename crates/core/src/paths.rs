use std::path::PathBuf;

/// Where Sharee keeps its state (`%APPDATA%\Sharee` by default).
#[derive(Clone, Debug)]
pub struct AppPaths {
    pub root: PathBuf,
}

impl AppPaths {
    pub fn default_root() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Sharee")
    }

    pub fn new(root: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.toml")
    }
    pub fn identity(&self) -> PathBuf {
        self.root.join("identity.json")
    }
    pub fn trusted(&self) -> PathBuf {
        self.root.join("trusted.json")
    }
    pub fn history(&self) -> PathBuf {
        self.root.join("history.json")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
}

static DOWNLOAD_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Where received files go by default, on systems where only the app's host knows
/// (Android). Call once, before loading settings.
pub fn set_default_download_dir(dir: PathBuf) {
    let _ = DOWNLOAD_DIR.set(dir);
}

pub fn default_download_dir() -> PathBuf {
    if let Some(dir) = DOWNLOAD_DIR.get() {
        return dir.clone();
    }
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
}
