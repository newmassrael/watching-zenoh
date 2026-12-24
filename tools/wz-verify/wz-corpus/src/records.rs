// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Records of the planner's store (`scripts/lib/plan_store.py`, its module docstring): a cache of
//! the machine's, each record named by a digest of every input of its bytes, written by a rename,
//! the least recently used let go. One let go, or one that cannot be written, costs the work again
//! and changes no answer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// The variable that names the planner's store in place of the user cache's.
const STORE_VARIABLE: &str = "WZ_PLAN_STORE";
/// The planner's store under the user cache.
const STORE: &str = "watching-zenoh/plan-store";
/// How many records of one kind are kept, and how many a trim past that leaves.
const MOST: usize = 2048;
const LEFT: usize = 1536;

/// The records of one kind.
pub struct Records {
    dir: PathBuf,
}

impl Records {
    /// The machine's records of the kind `name`; None where no directory of its user can be named.
    pub fn of_this_machine(name: &str) -> Option<Records> {
        let named = |variable: &str| {
            std::env::var_os(variable)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        named(STORE_VARIABLE)
            .or_else(|| named("XDG_CACHE_HOME").map(|cache| cache.join(STORE)))
            .or_else(|| named("HOME").map(|home| home.join(".cache").join(STORE)))
            .map(|store| Records::at(store.join(name)))
    }

    /// Those kept in `dir`.
    pub fn at(dir: PathBuf) -> Records {
        Records { dir }
    }

    /// The record named `key`.
    pub fn read(&self, key: &str) -> Option<String> {
        let path = self.dir.join(key);
        let kept = std::fs::read_to_string(&path).ok()?;
        // Its age is since it was last used, which a trim goes by; one it lets go now was read.
        if let Ok(file) = std::fs::File::options().append(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(kept)
    }

    /// Keep `text` under `key`.
    pub fn write(&self, key: &str, text: &str) {
        static WRITTEN: AtomicU64 = AtomicU64::new(0);
        let part = self.dir.join(format!(
            "{key}.{}.{}.tmp",
            std::process::id(),
            WRITTEN.fetch_add(1, Ordering::Relaxed)
        ));
        let kept = std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, self.dir.join(key)));
        if kept.is_err() {
            let _ = std::fs::remove_file(&part);
            return;
        }
        self.trim(MOST, LEFT);
    }

    /// Past `most` files, let go of the least recently used down to `left`.
    fn trim(&self, most: usize, left: usize) {
        let Ok(listed) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut held: Vec<(SystemTime, PathBuf)> = listed
            .flatten()
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
            .collect();
        if held.len() <= most {
            return;
        }
        held.sort();
        for (_, path) in &held[..held.len() - left] {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Records;
    use crate::scratch::TempDir;

    #[test]
    fn past_the_most_the_least_recently_used_go() {
        let dir = TempDir::new("wz-records-").unwrap();
        for (name, age) in [("old", 30), ("used", 20), ("new", 10)] {
            let path = dir.path.join(name);
            std::fs::write(&path, "").unwrap();
            let then =
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(100 - age);
            std::fs::File::options()
                .append(true)
                .open(&path)
                .unwrap()
                .set_modified(then)
                .unwrap();
        }
        let records = Records::at(dir.path.clone());
        records.trim(3, 1);
        assert_eq!(std::fs::read_dir(&dir.path).unwrap().count(), 3);
        // Reading it back makes it the last used.
        assert_eq!(records.read("old").as_deref(), Some(""));
        records.trim(2, 1);
        assert!(dir.path.join("old").is_file());
        assert_eq!(std::fs::read_dir(&dir.path).unwrap().count(), 1);
    }

    #[test]
    fn a_record_is_read_back_whole_and_one_never_written_is_none() {
        let dir = TempDir::new("wz-records-").unwrap();
        let records = Records::at(dir.path.join("made"));
        assert_eq!(records.read("a"), None);
        records.write("a", "one\n");
        assert_eq!(records.read("a").as_deref(), Some("one\n"));
        // Red if a part of a write is left beside the record.
        assert_eq!(std::fs::read_dir(dir.path.join("made")).unwrap().count(), 1);
    }
}
