//! Turns the user's selection (files and folders) into offer items.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::protocol::{ItemKind, OfferItem};

#[derive(Clone, Debug)]
pub struct SourceItem {
    pub abs: PathBuf,
    pub offer: OfferItem,
}

fn mtime_of(md: &std::fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".into())
}

/// Scans files/folders. Folders are walked recursively (symlinked folders are not
/// followed). Duplicate top-level names get " (2)" suffixes.
pub fn scan_sources(paths: &[PathBuf]) -> io::Result<Vec<SourceItem>> {
    let mut out = Vec::new();
    let mut top_names: HashSet<String> = HashSet::new();
    for p in paths {
        let handle = crate::transfer::handles::get(p);
        let folder = crate::transfer::handles::folder(p);
        let md = match handle.is_some() || folder.is_some() {
            true => None,
            false => Some(std::fs::metadata(p)?),
        };
        let is_file = folder.is_none() && md.as_ref().map(|m| m.is_file()).unwrap_or(true);
        let mut top = name_of(p);
        if !top_names.insert(top.to_lowercase()) {
            let base = top.clone();
            let mut i = 2;
            loop {
                top = match base.rsplit_once('.') {
                    Some((s, e)) if is_file && !s.is_empty() => format!("{s} ({i}).{e}"),
                    _ => format!("{base} ({i})"),
                };
                if top_names.insert(top.to_lowercase()) {
                    break;
                }
                i += 1;
            }
        }
        if let Some(files) = folder {
            handle_folder(p, &top, &files, &mut out);
        } else if md.as_ref().map(|m| m.is_dir()).unwrap_or(false) {
            walk(p, &top, &mut out)?;
        } else {
            out.push(SourceItem {
                abs: p.clone(),
                offer: OfferItem {
                    path: top,
                    kind: ItemKind::File,
                    size: handle
                        .as_ref()
                        .map(|h| h.size)
                        .or(md.as_ref().map(|m| m.len()))
                        .unwrap_or(0),
                    mtime: handle
                        .as_ref()
                        .map(|h| h.mtime)
                        .or(md.as_ref().map(mtime_of))
                        .unwrap_or(0),
                },
            });
        }
    }
    Ok(out)
}

fn dir_item(abs: &Path, rel: &str) -> SourceItem {
    SourceItem {
        abs: abs.to_path_buf(),
        offer: OfferItem {
            path: rel.to_string(),
            kind: ItemKind::Dir,
            size: 0,
            mtime: 0,
        },
    }
}

/// A folder of open handles (`handles::register_folder`).
fn handle_folder(root: &Path, top: &str, files: &[String], out: &mut Vec<SourceItem>) {
    out.push(dir_item(root, top));
    let mut dirs: HashSet<String> = HashSet::new();
    for file in files {
        let abs = root.join(file);
        let Some(h) = crate::transfer::handles::get(&abs) else { continue };
        for (i, _) in file.match_indices('/') {
            if dirs.insert(file[..i].to_string()) {
                out.push(dir_item(&root.join(&file[..i]), &format!("{top}/{}", &file[..i])));
            }
        }
        out.push(SourceItem {
            abs,
            offer: OfferItem {
                path: format!("{top}/{file}"),
                kind: ItemKind::File,
                size: h.size,
                mtime: h.mtime,
            },
        });
    }
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<SourceItem>) -> io::Result<()> {
    out.push(dir_item(dir, rel));
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let child_rel = format!("{rel}/{}", e.file_name().to_string_lossy());
        let Ok(smd) = std::fs::symlink_metadata(&path) else { continue };
        if smd.file_type().is_symlink() {
            // Follow file links, skip directory links (avoids cycles).
            match std::fs::metadata(&path) {
                Ok(md) if md.is_file() => out.push(SourceItem {
                    abs: path,
                    offer: OfferItem {
                        path: child_rel,
                        kind: ItemKind::File,
                        size: md.len(),
                        mtime: mtime_of(&md),
                    },
                }),
                _ => {}
            }
        } else if smd.is_dir() {
            walk(&path, &child_rel, out)?;
        } else if smd.is_file() {
            out.push(SourceItem {
                abs: path,
                offer: OfferItem {
                    path: child_rel,
                    kind: ItemKind::File,
                    size: smd.len(),
                    mtime: mtime_of(&smd),
                },
            });
        }
    }
    Ok(())
}

/// "photo.jpg", "3 items", "Holiday (120 files)".
pub fn describe(items: &[SourceItem], text: Option<&str>) -> String {
    let files = items.iter().filter(|i| i.offer.kind == ItemKind::File).count();
    let tops: Vec<&str> = items
        .iter()
        .map(|i| i.offer.path.split('/').next().unwrap_or(""))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    match (tops.len(), text) {
        (0, Some(t)) => {
            let t: String = t.chars().take(40).collect();
            format!("Text: “{t}”")
        }
        (0, None) => "Nothing".into(),
        (1, _) if files <= 1 && items.len() == 1 => tops[0].to_string(),
        (1, _) => format!("{} ({files} files)", tops[0]),
        (n, _) => format!("{n} items ({files} files)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_tree_and_dedupes() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        std::fs::create_dir_all(a.join("sub/empty")).unwrap();
        std::fs::write(a.join("x.txt"), "hello").unwrap();
        std::fs::write(a.join("sub/y.bin"), [0u8; 10]).unwrap();
        let other = d.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("x.txt"), "dup").unwrap();

        let items = scan_sources(&[a.clone(), a.join("x.txt"), other.join("x.txt")]).unwrap();
        let paths: Vec<&str> = items.iter().map(|i| i.offer.path.as_str()).collect();
        assert!(paths.contains(&"a"));
        assert!(paths.contains(&"a/sub/empty"));
        assert!(paths.contains(&"a/sub/y.bin"));
        assert!(paths.contains(&"x.txt"));
        assert!(paths.contains(&"x (2).txt"));
        assert_eq!(describe(&items, None), "3 items (4 files)");
    }
}
