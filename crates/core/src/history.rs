//! Transfer history (last 500 transfers, pruned by age).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::util::now_unix;

const MAX_ENTRIES: usize = 500;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    pub id: u64,
    pub time: u64,
    pub incoming: bool,
    pub peer_name: String,
    pub peer_id: String,
    pub title: String,
    pub bytes: u64,
    pub ok: bool,
    pub message: String,
    pub duration_secs: f64,
    pub link: String,
    /// Received: where the top-level items were saved. Sent: the source paths.
    pub paths: Vec<String>,
}

pub struct History {
    path: PathBuf,
    entries: Vec<HistoryEntry>,
}

impl History {
    pub fn load(path: PathBuf) -> Self {
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        Self { path, entries }
    }

    fn save(&self) {
        if let Ok(t) = serde_json::to_string(&self.entries) {
            if let Err(e) = std::fs::write(&self.path, t) {
                tracing::warn!("saving history: {e}");
            }
        }
    }

    pub fn add(&mut self, e: HistoryEntry, keep_days: u32) {
        self.entries.insert(0, e);
        self.prune(keep_days);
        self.save();
    }

    pub fn prune(&mut self, keep_days: u32) {
        if keep_days > 0 {
            let cutoff = now_unix().saturating_sub(keep_days as u64 * 86_400);
            self.entries.retain(|e| e.time >= cutoff);
        }
        self.entries.truncate(MAX_ENTRIES);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    pub fn list(&self) -> Vec<HistoryEntry> {
        self.entries.clone()
    }

    pub fn get(&self, id: u64) -> Option<HistoryEntry> {
        self.entries.iter().find(|e| e.id == id).cloned()
    }
}
