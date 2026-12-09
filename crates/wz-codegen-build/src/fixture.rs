// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The door a test goes through for a test fixture: something the tree can build and cargo does
//! not (a foreign oracle built with CMake), declared in `scripts/lib/fixtures.toml` and kept by
//! `scripts/lib/fixtures.py`, which builds it once per machine for each state of its inputs and
//! links its products into this tree (docs/design/test-fixtures.md).
//!
//! A test that needs one asks for it by name, so a test run by itself provides its own fixture
//! instead of panicking with a step for someone to run first, and the lanes run the same program,
//! so a test and its lane read one product under one key. A fixture that cannot be made fails the
//! test with the reason: it is never a skip.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::checkout_root;

/// The program that keeps the fixtures, relative to the checkout.
pub const FIXTURES_PROGRAM: &str = "scripts/lib/fixtures.py";

/// What `fixtures.py` prints in front of the reason when it cannot make a fixture.
const FAIL_MARK: &str = "fixtures: FAIL ";

/// Run `ensure` as `command` states it and read its answer: the store entry on the last line of
/// its standard output, or the reason it gave. Its standard error, the build's progress, goes
/// where the caller's goes.
fn answer(mut command: Command) -> Result<PathBuf, String> {
    let shown = format!("{command:?}");
    let out = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{shown} did not start: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(str::trim);
    if !out.status.success() {
        let reason = text
            .lines()
            .find_map(|l| l.strip_prefix(FAIL_MARK))
            .unwrap_or("it gave no reason; its output is above");
        return Err(format!("{shown} ended with {}: {reason}", out.status));
    }
    match last {
        Some(entry) => Ok(PathBuf::from(entry)),
        None => Err(format!("{shown} succeeded and named no store entry")),
    }
}

/// The `ensure` command for fixture `name` of the checkout at `checkout`.
fn ensure_command(checkout: &Path, name: &str) -> Command {
    let mut command = Command::new("python3");
    command
        .arg(checkout.join(FIXTURES_PROGRAM))
        .args(["ensure", name])
        .current_dir(checkout);
    command
}

/// Make fixture `name` present in this tree: its products are linked at the tree paths their
/// resolvers read. Returns its store entry, or why it could not be made. Asked once per process
/// and name; a second caller waits for the first and gets its answer.
pub fn try_ensure_fixture(name: &str) -> Result<PathBuf, String> {
    static ASKED: OnceLock<Mutex<HashMap<String, Result<PathBuf, String>>>> = OnceLock::new();
    let mut asked = ASKED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    asked
        .entry(name.to_owned())
        .or_insert_with(|| answer(ensure_command(&checkout_root(), name)))
        .clone()
}

/// [`try_ensure_fixture`], and a test that cannot have its fixture fails with the reason.
pub fn ensure_fixture(name: &str) -> PathBuf {
    try_ensure_fixture(name).unwrap_or_else(|why| {
        panic!("the test fixture `{name}` (scripts/lib/fixtures.toml) could not be made: {why}")
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn the_answer_is_the_entry_the_program_names_last() {
        assert_eq!(
            answer(sh("echo building; echo /store/fixtures/x/0123")),
            Ok(PathBuf::from("/store/fixtures/x/0123"))
        );
    }

    #[test]
    fn a_program_that_fails_answers_with_its_reason() {
        let got = answer(sh("echo 'fixtures: FAIL the recipe of x exited 7'; exit 1"));
        let why = got.expect_err("a failed ensure was taken for an entry");
        assert!(why.contains("the recipe of x exited 7"), "{why}");
    }

    #[test]
    fn a_failure_without_a_reason_is_still_a_failure() {
        let why = answer(sh("exit 3")).expect_err("a failed ensure was taken for an entry");
        assert!(why.contains("gave no reason"), "{why}");
    }

    #[test]
    fn a_success_that_names_no_entry_is_an_error() {
        let why = answer(sh("exit 0")).expect_err("an empty answer was taken for an entry");
        assert!(why.contains("named no store entry"), "{why}");
    }

    #[test]
    fn a_program_that_does_not_start_is_an_error() {
        let why = answer(Command::new("/nonexistent/fixtures-program"))
            .expect_err("a program that did not start answered");
        assert!(why.contains("did not start"), "{why}");
    }

    #[test]
    fn the_command_runs_the_fixture_program_of_the_checkout() {
        let command = ensure_command(Path::new("/tree"), "zenoh-pico");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(command.get_program(), "python3");
        assert_eq!(
            args,
            [
                Path::new("/tree/scripts/lib/fixtures.py").as_os_str(),
                "ensure".as_ref(),
                "zenoh-pico".as_ref()
            ]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/tree")));
    }
}
