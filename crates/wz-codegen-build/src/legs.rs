// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The legs of a regeneration (`xtask regen`), run beside one another.
//!
//! Legs at work together may not share a directory: one drops the files it no longer makes, and two
//! that write one file leave whichever came last. So a leg states the directories it writes, is
//! handed a path in no other, and a table in which two state the same one is refused before a leg
//! starts.

use std::path::{Path, PathBuf};
use std::time::Instant;

/// One part of a regeneration.
pub struct Leg {
    /// What a caller names it by.
    pub name: &'static str,
    /// The directories it writes, each a name directly under the generated tree.
    pub writes: &'static [&'static str],
    /// Its work, on the repository root.
    pub run: fn(&Path, &LegOut<'_>),
}

/// Where one leg may write.
pub struct LegOut<'a> {
    out: &'a Path,
    leg: &'a Leg,
}

impl LegOut<'_> {
    /// The directory `name` of the generated tree, made when it is not there. Panics on one the
    /// leg does not state.
    pub fn dir(&self, name: &str) -> PathBuf {
        assert!(
            self.leg.writes.contains(&name),
            "the leg `{}` writes {name}, which it does not state ({:?})",
            self.leg.name,
            self.leg.writes
        );
        let dir = self.out.join(name);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("create {}: {e}", dir.display()));
        dir
    }
}

/// Run `legs` beside one another on the repository `root`, each writing under `out`, and say how
/// long each took. Every leg runs to its end before this panics, naming those that failed.
pub fn run_legs(root: &Path, out: &Path, legs: &[Leg]) {
    if let Some((one, other, dir)) = shared_directory(legs) {
        panic!("the legs `{one}` and `{other}` both write {dir}; nothing was generated");
    }
    let failed: Vec<&str> = std::thread::scope(|scope| {
        let running: Vec<_> = legs
            .iter()
            .map(|leg| {
                let work = scope.spawn(move || {
                    let start = Instant::now();
                    (leg.run)(root, &LegOut { out, leg });
                    println!("{} took {:.1} s", leg.name, start.elapsed().as_secs_f64());
                });
                (leg.name, work)
            })
            .collect();
        running
            .into_iter()
            .filter_map(|(name, work)| work.join().is_err().then_some(name))
            .collect()
    });
    assert!(failed.is_empty(), "the legs that failed: {failed:?}");
}

/// Two of `legs` that state one directory, and the directory.
fn shared_directory(legs: &[Leg]) -> Option<(&'static str, &'static str, &'static str)> {
    legs.iter().enumerate().find_map(|(at, one)| {
        legs[at + 1..].iter().find_map(|other| {
            let dir = one.writes.iter().find(|dir| other.writes.contains(dir))?;
            Some((one.name, other.name, *dir))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_codecs(_: &Path, out: &LegOut<'_>) {
        std::fs::write(out.dir("codecs").join("a.rs"), "a").expect("write");
    }

    fn write_machines(root: &Path, out: &LegOut<'_>) {
        let source = std::fs::read(root.join("machine")).expect("the root is the repository's");
        std::fs::write(out.dir("machines").join("m.rs"), source).expect("write");
    }

    fn stray(_: &Path, out: &LegOut<'_>) {
        let _refused = wz_test_panics::expected();
        out.dir("machines");
    }

    const CODECS: Leg = Leg {
        name: "codecs",
        writes: &["codecs"],
        run: write_codecs,
    };
    const MACHINES: Leg = Leg {
        name: "machines",
        writes: &["session", "machines"],
        run: write_machines,
    };

    fn repository() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("machine"), "m").expect("write");
        dir
    }

    #[test]
    fn each_leg_writes_the_directories_it_states() {
        let root = repository();
        let out = root.path().join("out");
        run_legs(root.path(), &out, &[CODECS, MACHINES]);
        let read = |file: &str| std::fs::read_to_string(out.join(file)).expect(file);
        assert_eq!(read("codecs/a.rs"), "a");
        assert_eq!(read("machines/m.rs"), "m");
        assert!(!out.join("session").exists());
    }

    #[test]
    fn two_legs_of_one_directory_are_refused_before_either_runs() {
        let root = repository();
        let out = root.path().join("out");
        let beside = Leg {
            name: "beside",
            writes: &["other", "machines"],
            run: stray,
        };
        let ran = std::panic::catch_unwind(|| {
            run_legs(root.path(), &out, &[CODECS, MACHINES, beside]);
        });
        let why = *ran
            .expect_err("a refusal")
            .downcast::<String>()
            .expect("a text");
        assert_eq!(
            why,
            "the legs `machines` and `beside` both write machines; nothing was generated"
        );
        assert!(!out.exists());
    }

    /// The other leg's work is done all the same, and the failure names the one that failed.
    #[test]
    fn a_leg_that_writes_what_it_does_not_state_fails_alone() {
        let root = repository();
        let out = root.path().join("out");
        let strays = Leg {
            name: "strays",
            writes: &["other"],
            run: stray,
        };
        let ran = std::panic::catch_unwind(|| run_legs(root.path(), &out, &[strays, CODECS]));
        let why = *ran
            .expect_err("a failure")
            .downcast::<String>()
            .expect("a text");
        assert_eq!(why, "the legs that failed: [\"strays\"]");
        assert!(out.join("codecs/a.rs").is_file());
        assert!(!out.join("machines").exists());
    }
}
