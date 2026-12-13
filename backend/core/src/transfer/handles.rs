//! Files that are only reachable through an open handle.
//!
//! Android hands apps an open file descriptor for a picked or shared document, not a
//! path. Such a file is registered here under a made-up path, which then works as a
//! source everywhere a real path does (staging, scanning, sending, resuming).

use parking_lot::Mutex;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct Handle {
    pub file: Arc<File>,
    pub size: u64,
    /// Modification time, unix seconds (0 = unknown).
    pub mtime: u64,
}

/// Most handles kept open; the oldest go first.
const MAX: usize = 8000;

#[derive(Default)]
struct Open {
    next: u64,
    files: HashMap<PathBuf, (u64, Handle)>,
    /// Picked folders: their files, relative to the folder.
    folders: HashMap<PathBuf, Vec<String>>,
}

impl Open {
    fn new_path(&mut self, name: &str) -> PathBuf {
        self.next += 1;
        let name = name.replace(['/', '\\'], "_");
        let name = match name.as_str() {
            "" | "." | ".." => "file",
            n => n,
        };
        PathBuf::from(format!("/sharee-handle/{}/{name}", self.next))
    }

    fn insert(&mut self, path: PathBuf, handle: Handle) {
        if self.files.len() >= MAX {
            let oldest = self.files.iter().min_by_key(|(_, (n, _))| *n).map(|(p, _)| p.clone());
            if let Some(p) = oldest {
                self.files.remove(&p);
            }
        }
        self.next += 1;
        self.files.insert(path, (self.next, handle));
    }
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);

/// Registers an open file and returns the path that stands for it.
pub fn register(name: &str, file: File, size: u64, mtime: u64) -> PathBuf {
    let mut open = OPEN.lock();
    let open = open.get_or_insert_with(Open::default);
    let path = open.new_path(name);
    open.insert(path.clone(), Handle { file: Arc::new(file), size, mtime });
    path
}

/// Registers an empty folder; fill it with [`add_to_folder`].
pub fn register_folder(name: &str) -> PathBuf {
    let mut open = OPEN.lock();
    let open = open.get_or_insert_with(Open::default);
    let path = open.new_path(name);
    open.folders.insert(path.clone(), Vec::new());
    path
}

/// Adds a file to a registered folder; `rel` uses `/` ("2024/photo.jpg").
pub fn add_to_folder(folder: &Path, rel: &str, file: File, size: u64, mtime: u64) {
    let rel: Vec<&str> = rel.split('/').filter(|c| !matches!(*c, "" | "." | "..")).collect();
    let rel = rel.join("/");
    let mut open = OPEN.lock();
    let open = open.get_or_insert_with(Open::default);
    let Some(list) = open.folders.get_mut(folder) else { return };
    if !rel.is_empty() {
        list.push(rel.clone());
        open.insert(folder.join(rel), Handle { file: Arc::new(file), size, mtime });
    }
}

pub fn get(path: &Path) -> Option<Handle> {
    OPEN.lock().as_ref()?.files.get(path).map(|(_, h)| h.clone())
}

/// The files of a registered folder.
pub fn folder(path: &Path) -> Option<Vec<String>> {
    OPEN.lock().as_ref()?.folders.get(path).cloned()
}

/// Like [`Path::exists`], but knows about registered handles.
pub fn exists(path: &Path) -> bool {
    get(path).is_some() || folder(path).is_some() || path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_handle_is_scanned_and_sized_like_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("x");
        std::fs::File::create(&real).unwrap().write_all(b"hello").unwrap();
        let p = register("holiday/photo.jpg", File::open(&real).unwrap(), 5, 1234);
        assert!(exists(&p));
        let items = crate::transfer::scan::scan_sources(&[p.clone()]).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].offer.path, "holiday_photo.jpg");
        assert_eq!((items[0].offer.size, items[0].offer.mtime), (5, 1234));
        assert_eq!(crate::util::total_size_up_to(&[p], 100), 5);
        assert!(!exists(Path::new("/sharee-handle/0/nope")));
    }

    #[test]
    fn a_folder_of_handles_keeps_its_structure() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("x");
        std::fs::write(&real, b"hello").unwrap();
        let f = register_folder("Trip");
        add_to_folder(&f, "a.txt", File::open(&real).unwrap(), 5, 0);
        add_to_folder(&f, "day/../one/b.txt", File::open(&real).unwrap(), 5, 0);
        let items = crate::transfer::scan::scan_sources(&[f.clone()]).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.offer.path.as_str()).collect();
        assert_eq!(
            names,
            ["Trip", "Trip/a.txt", "Trip/day", "Trip/day/one", "Trip/day/one/b.txt"]
        );
        assert!(get(&items[4].abs).is_some());
        assert_eq!(crate::util::total_size_up_to(&[f], 100), 10);
    }
}
