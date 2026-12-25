// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the grammar reads of a Rust file, kept by the file's content. Parsing the sources of the
//! tree is most of what a gate that asks what their types hold takes, and two trees such a gate is
//! asked of in a row differ in a few files.
//!
//! The readings of one reader are in [`PACKS`] records of the planner's store, each file's in the
//! record its blob id begins with, a line a file. A record's name does not hold its files, so a tree
//! that moved some reads the others again; each line names its own content, and one that does not
//! read is a file parsed. Two processes that write one record leave the later one's, and the other's
//! files are parsed when they are next asked.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::records::Records;
use crate::{ObjectId, Shapes, Syntax};

/// How many records the readings of one reader are dealt into: what one that moved writes again.
const PACKS: usize = 256;
/// How many times a record is written with a reading nobody asked for before it is left out.
const UNASKED: usize = 8;

/// The readings kept in one place by one reader.
pub struct Readings {
    records: Records,
    reader: String,
    packs: Vec<Mutex<Option<Pack>>>,
}

#[derive(Default)]
struct Pack {
    files: BTreeMap<String, Reading>,
    /// Whether it holds a reading its record does not.
    moved: bool,
}

/// What was read of one content, as its line holds it.
struct Reading {
    text: Arc<str>,
    /// How many times its record was written since it was last asked for.
    unasked: usize,
    asked: bool,
}

impl Readings {
    /// Those in `records` of the reader whose sources `reader` names.
    pub fn new(records: Records, reader: &str) -> Readings {
        Readings {
            records,
            reader: reader.to_string(),
            packs: (0..PACKS).map(|_| Mutex::new(None)).collect(),
        }
    }

    fn name(&self, at: usize) -> String {
        format!("{}-{at:02x}", self.reader)
    }

    /// The pack at `at`, read when it is first asked for.
    fn pack(&self, at: usize) -> MutexGuard<'_, Option<Pack>> {
        let mut pack = self.packs[at]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if pack.is_none() {
            let kept = self.records.read(&self.name(at)).unwrap_or_default();
            let files = kept.lines().filter_map(|line| {
                let (blob, rest) = line.split_once(' ')?;
                let (unasked, text) = rest.split_once(' ')?;
                let reading = Reading {
                    text: text.into(),
                    unasked: unasked.parse().ok()?,
                    asked: false,
                };
                Some((blob.to_string(), reading))
            });
            *pack = Some(Pack {
                files: files.collect(),
                moved: false,
            });
        }
        pack
    }

    /// What was read of the content `blob` names.
    pub(crate) fn told(&self, blob: ObjectId) -> Option<(Syntax, Shapes)> {
        let (at, blob) = place(blob);
        let text = {
            let mut pack = self.pack(at);
            let reading = pack.as_mut()?.files.get_mut(&blob)?;
            reading.asked = true;
            Arc::clone(&reading.text)
        };
        serde_json::from_str(&text).ok()
    }

    /// Hold what was read of the content `blob` names.
    pub(crate) fn made(&self, blob: ObjectId, syntax: &Syntax, shapes: &Shapes) {
        let Ok(text) = serde_json::to_string(&(syntax, shapes)) else {
            return;
        };
        let (at, blob) = place(blob);
        let reading = Reading {
            text: text.into(),
            unasked: 0,
            asked: true,
        };
        if let Some(pack) = self.pack(at).as_mut() {
            pack.files.insert(blob, reading);
            pack.moved = true;
        }
    }

    /// Write each record a reading was made for.
    pub fn keep(&self) {
        for (at, pack) in self.packs.iter().enumerate() {
            let mut pack = pack.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(pack) = pack.as_mut().filter(|pack| pack.moved) else {
                continue;
            };
            let mut said = String::new();
            for (blob, reading) in &pack.files {
                let unasked = if reading.asked {
                    0
                } else {
                    reading.unasked + 1
                };
                if unasked <= UNASKED {
                    said.push_str(&format!("{blob} {unasked} {}\n", reading.text));
                }
            }
            self.records.write(&self.name(at), &said);
            pack.moved = false;
        }
    }
}

/// Which pack holds the readings of the content `blob` names, and its name there.
fn place(blob: ObjectId) -> (usize, String) {
    let name = blob.to_string();
    let at = usize::from_str_radix(&name[..2], 16).expect("two hexadecimal digits");
    (at, name)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::{Readings, UNASKED};
    use crate::records::Records;
    use crate::scratch::TempDir;
    use crate::Corpus;

    const ONE: &str = "mod under;\npub struct Row<T = u8> { a: Vec<T>, b: [u8; 4] }\n\
        impl Row { const N: i128 = -170141183460469231731687303715884105728; }\n\
        pub enum E { A(char), B = 3 }\nfn f(x: &mut Row) -> *const u8 { let y = x; g(y) }\n\
        #[cfg(all(feature = \"x\", not(test)))]\npub static S: &[&str] = &[\"a\\n b\"];\n";

    /// The readings kept in `dir` by the reader `reader`, as a new process finds them.
    fn kept(dir: &Path, reader: &str) -> Arc<Readings> {
        Arc::new(Readings::new(Records::at(dir.to_path_buf()), reader))
    }

    /// Reads `text` as a file with `readings`; whether its readings were told and not made.
    fn read(readings: &Arc<Readings>, text: &str) -> bool {
        let alone = Corpus::in_memory([("a.rs", text)]);
        let corpus = Corpus::in_memory([("a.rs", text)]).reading(Some(Arc::clone(readings)));
        let (file, alone) = (corpus.file("a.rs").unwrap(), alone.file("a.rs").unwrap());
        let told = readings.told(file.blob_id().unwrap()).is_some();
        // Red when what is told of a content is not what a parse of it says.
        assert_eq!(file.shapes().ok(), alone.shapes().ok());
        let said = |file: &crate::SourceFile| file.syntax().map(|syntax| format!("{syntax:?}"));
        assert_eq!(said(file), said(alone));
        told
    }

    #[test]
    fn a_content_that_was_read_is_told_by_the_reader_that_read_it() {
        let dir = TempDir::new("wz-readings-").unwrap();
        let first = kept(&dir.path, "r1");
        assert!(!read(&first, ONE));
        // Red when a second tree of one process parses what the first held.
        assert!(read(&first, ONE));
        // Red when what a process made is kept nowhere.
        assert!(!read(&kept(&dir.path, "r1"), ONE));
        first.keep();
        assert!(read(&kept(&dir.path, "r1"), ONE));
        // Red when another content, or another reader, is told it.
        assert!(!read(&kept(&dir.path, "r1"), &format!("{ONE}\n")));
        assert!(!read(&kept(&dir.path, "r2"), ONE));
        // Red when a content the grammar does not read is told as one it does.
        for _ in 0..2 {
            assert!(!read(&first, "fn ("));
        }
    }

    #[test]
    fn a_line_that_does_not_read_is_a_file_parsed_and_written_over() {
        let dir = TempDir::new("wz-readings-").unwrap();
        let first = kept(&dir.path, "r1");
        read(&first, ONE);
        first.keep();
        for record in std::fs::read_dir(&dir.path).unwrap() {
            let path = record.unwrap().path();
            let held = std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, &held[..held.len() / 2]).unwrap();
        }
        let again = kept(&dir.path, "r1");
        assert!(!read(&again, ONE));
        again.keep();
        assert!(read(&kept(&dir.path, "r1"), ONE));
    }

    #[test]
    fn a_reading_nobody_asks_for_goes_after_a_while() {
        let dir = TempDir::new("wz-readings-").unwrap();
        let first = kept(&dir.path, "r1");
        read(&first, ONE);
        let (at, one) = super::place(crate::ObjectId::of_blob(ONE.as_bytes()));
        first.keep();
        let mut writes = 0;
        // Another content of the same pack is made each time.
        for n in 0.. {
            let other = format!("fn f{n}() {{}}\n");
            if super::place(crate::ObjectId::of_blob(other.as_bytes())).0 != at {
                continue;
            }
            let next = kept(&dir.path, "r1");
            let held = next.pack(at).as_ref().unwrap().files.contains_key(&one);
            // Red when a record holds every content it ever did, or lets one go at the next write.
            assert_eq!(held, writes <= UNASKED, "after {writes} write(s)");
            if !held {
                break;
            }
            read(&next, &other);
            next.keep();
            writes += 1;
        }
    }
}
