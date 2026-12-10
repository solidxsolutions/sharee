//! The installer payload for the Flutter UI: a whole directory tree packed into one
//! blob that `build.rs` embeds and `win.rs` unpacks into the install folder.
//!
//! Format (all integers little-endian):
//! ```text
//! magic  b"SHR1"
//! u32    entry count
//! per entry:
//!   u32    path length in bytes
//!   path   UTF-8, '/'-separated, relative
//!   u64    data length
//!   data   file bytes
//! ```
//! The blob is LZ4-compressed by the caller (`lz4_flex::compress_prepend_size`), like
//! the single-exe payloads. Paths are validated on unpack: nothing may escape the
//! install folder.

#![allow(dead_code)] // pack/read are used by build.rs, unpack by the installer

use std::io;
use std::path::Path;

const MAGIC: &[u8; 4] = b"SHR1";

/// One file in the tree: a `/`-separated relative path and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Recursively reads every file under `root` into a sorted list of [TreeEntry]s.
/// `*.pdb` files are skipped (debug symbols, not needed at runtime).
/// `Ok(None)` means the directory does not exist.
pub fn read_tree(root: &Path) -> io::Result<Option<Vec<TreeEntry>>> {
    if !root.is_dir() {
        return Ok(None);
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = entry.metadata()?;
            if meta.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("pdb")) != Some(true) {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(TreeEntry { path: rel, bytes: std::fs::read(&path)? });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Some(out))
}

/// Serialises entries into the blob (uncompressed; LZ4 is applied by the caller).
pub fn pack_tree(entries: &[TreeEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        let path = e.path.as_bytes();
        out.extend_from_slice(&(path.len() as u32).to_le_bytes());
        out.extend_from_slice(path);
        out.extend_from_slice(&(e.bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(&e.bytes);
    }
    out
}

fn checked_sub(blob: &[u8], at: usize, len: usize) -> io::Result<&[u8]> {
    blob.get(at..at + len)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "payload truncated"))
}

/// A relative payload path that is safe to join onto the install folder: `/`-separated,
/// no drive letters, no `..`, no empty components.
fn safe_rel_path(path: &str) -> io::Result<String> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains(':')
        || path.contains('\\')
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unsafe payload path: {path:?}")));
    }
    for c in path.split('/') {
        if c.is_empty() || c == "." || c == ".." {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unsafe payload path: {path:?}")));
        }
    }
    Ok(path.to_string())
}

/// Parses a blob back into entries, validating every path. Sizes are checked before
/// reading so a damaged payload cannot make the installer allocate wildly.
pub fn unpack_tree(blob: &[u8]) -> io::Result<Vec<TreeEntry>> {
    let mut at = 0;
    if checked_sub(blob, at, 4)? != MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad payload magic"));
    }
    at += 4;
    let count = u32::from_le_bytes(checked_sub(blob, at, 4)?.try_into().unwrap()) as usize;
    at += 4;
    let mut out = Vec::new();
    for _ in 0..count {
        let plen = u32::from_le_bytes(checked_sub(blob, at, 4)?.try_into().unwrap()) as usize;
        at += 4;
        let path = std::str::from_utf8(checked_sub(blob, at, plen)?)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "payload path is not UTF-8"))?;
        let path = safe_rel_path(path)?;
        at += plen;
        let dlen = u64::from_le_bytes(checked_sub(blob, at, 8)?.try_into().unwrap()) as usize;
        at += 8;
        let bytes = checked_sub(blob, at, dlen)?.to_vec();
        at += dlen;
        out.push(TreeEntry { path, bytes });
    }
    if at != blob.len() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "trailing payload bytes"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<TreeEntry> {
        vec![
            TreeEntry { path: "sharee_ui.exe".into(), bytes: b"MZ exe".to_vec() },
            TreeEntry { path: "data/flutter_assets/assets/rive/rocket.riv".into(), bytes: vec![1, 2, 3, 4, 5] },
            TreeEntry { path: "flutter_windows.dll".into(), bytes: vec![0u8; 300] },
        ]
    }

    #[test]
    fn tree_round_trip() {
        let blob = pack_tree(&entries());
        assert_eq!(unpack_tree(&blob).unwrap(), entries());
    }

    #[test]
    fn rejects_unsafe_paths() {
        for path in ["../evil.txt", "c:/evil.txt", "/abs.txt", "a//b", "..", "a/../b", ""] {
            let e = TreeEntry { path: path.into(), bytes: vec![1] };
            assert!(unpack_tree(&pack_tree(&[e])).is_err(), "path accepted: {path:?}");
        }
    }

    #[test]
    fn rejects_damaged_payloads() {
        let blob = pack_tree(&entries());
        assert!(unpack_tree(&blob[..blob.len() / 2]).is_err());
        assert!(unpack_tree(b"XXXX").is_err());
        let mut trailing = blob.clone();
        trailing.push(0);
        assert!(unpack_tree(&trailing).is_err());
    }

    #[test]
    fn read_tree_sorts_and_skips_pdbs() {
        let dir = std::env::temp_dir().join("sharee-payload-readtree-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data/sub")).unwrap();
        std::fs::write(dir.join("sharee_ui.exe"), b"exe").unwrap();
        std::fs::write(dir.join("debug.pdb"), b"symbols").unwrap();
        std::fs::write(dir.join("data/sub/x.dll"), b"dll").unwrap();
        let tree = read_tree(&dir).unwrap().expect("dir exists");
        assert_eq!(
            tree.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            vec!["data/sub/x.dll", "sharee_ui.exe"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
