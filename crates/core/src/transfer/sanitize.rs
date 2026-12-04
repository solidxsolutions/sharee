//! Receiver-side path sanitising: whatever the sender claims, files land inside the
//! save folder with Windows-safe names.

use std::path::{Component, Path, PathBuf};

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn clean_component(c: &str) -> Option<String> {
    if c.is_empty() || c == "." {
        return None; // skipped
    }
    let mut s: String = c
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\' => '_',
            ch if (ch as u32) < 32 => '_',
            ch => ch,
        })
        .collect();
    // Windows silently drops trailing dots/spaces, which could alias other names.
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    if s.is_empty() {
        s.push('_');
    }
    let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        s.insert(0, '_');
    }
    // Keep components within NTFS limits (255 UTF-16 units; be conservative on bytes).
    if s.len() > 200 {
        let mut end = 200;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    Some(s)
}

/// Converts a sender-supplied relative path into a safe relative path.
/// Returns None for paths that try to escape (`..`) or are empty.
pub fn sanitize_rel_path(p: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for raw in p.split(['/', '\\']) {
        if raw == ".." {
            return None;
        }
        if let Some(c) = clean_component(raw) {
            out.push(c);
        }
    }
    if out.as_os_str().is_empty() {
        return None;
    }
    // Defence in depth: only plain components may remain.
    if out.components().all(|c| matches!(c, Component::Normal(_))) {
        Some(out)
    } else {
        None
    }
}

/// Joins a sanitised relative path to the save root, refusing anything outside it.
pub fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let r = sanitize_rel_path(rel)?;
    let full = root.join(r);
    full.starts_with(root).then_some(full)
}

/// "photo.jpg" → "photo (1).jpg", "photo (2).jpg"... first name that doesn't exist.
pub fn unique_path(p: &Path) -> PathBuf {
    unique_path_with(p, |c| c.exists())
}

/// Like [`unique_path`], with a custom "is this name taken?" test.
pub fn unique_path_with(p: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    if !taken(p) {
        return p.to_path_buf();
    }
    let parent = p.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = p.extension().map(|e| e.to_string_lossy().into_owned());
    for i in 1..10_000 {
        let name = match &ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let cand = parent.join(name);
        if !taken(&cand) {
            return cand;
        }
    }
    p.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal() {
        assert_eq!(sanitize_rel_path("../secret"), None);
        assert_eq!(sanitize_rel_path("a/../../b"), None);
        assert_eq!(sanitize_rel_path("a\\..\\b"), None);
        assert_eq!(sanitize_rel_path(""), None);
        assert_eq!(sanitize_rel_path("/"), None);
    }

    #[test]
    fn neutralises_absolute_and_streams() {
        let root = Path::new(r"C:\Users\x\Downloads");
        let p = safe_join(root, r"C:\Windows\System32\evil.dll").unwrap();
        assert!(p.starts_with(root));
        assert!(p.ends_with(Path::new("C_").join("Windows").join("System32").join("evil.dll")));
        let p = safe_join(root, "file.txt:hidden").unwrap();
        assert_eq!(p.file_name().unwrap(), "file.txt_hidden");
        let p = safe_join(root, "//server/share/x").unwrap();
        assert!(p.starts_with(root));
    }

    #[test]
    fn reserved_names_and_trailing_dots() {
        assert_eq!(sanitize_rel_path("CON").unwrap(), PathBuf::from("_CON"));
        assert_eq!(sanitize_rel_path("nul.txt").unwrap(), PathBuf::from("_nul.txt"));
        assert_eq!(sanitize_rel_path("com1 .log").unwrap(), PathBuf::from("_com1 .log"));
        assert_eq!(sanitize_rel_path("report. . ").unwrap(), PathBuf::from("report"));
        assert_eq!(sanitize_rel_path("dir/./a.txt").unwrap(), PathBuf::from("dir").join("a.txt"));
        assert_eq!(sanitize_rel_path("a?b*c.txt").unwrap(), PathBuf::from("a_b_c.txt"));
    }

    #[test]
    fn unique_names() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        assert_eq!(unique_path(&p), p);
        std::fs::write(&p, "x").unwrap();
        assert_eq!(unique_path(&p), d.path().join("a (1).txt"));
        std::fs::write(d.path().join("a (1).txt"), "x").unwrap();
        assert_eq!(unique_path(&p), d.path().join("a (2).txt"));
    }
}
