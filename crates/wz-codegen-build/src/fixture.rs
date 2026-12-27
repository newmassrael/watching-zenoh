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

/// The variable that hands a child the fixtures this process made for it: a line for each, its name,
/// a tab and its store entry.
const MADE: &str = "WZ_MADE_FIXTURES";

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

/// The `ensure` command for fixture `name` of the checkout at `checkout`, with `vars` set for it:
/// the form of the fixture a test asks for, read by the fixture's recipe (`WZ_FIXTURE_FEATURES`).
fn ensure_command(checkout: &Path, name: &str, vars: &[(&str, &str)]) -> Command {
    let mut command = Command::new("python3");
    command
        .arg(checkout.join(FIXTURES_PROGRAM))
        .args(["ensure", name])
        .envs(vars.iter().copied())
        .current_dir(checkout);
    command
}

/// The store entry of `name` among those the lines of [`MADE`] hand on.
fn made_by_the_parent(made: Option<&str>, name: &str) -> Option<PathBuf> {
    let mut lines = made?.lines().filter_map(|line| line.split_once('\t'));
    lines.find_map(|(made, entry)| (made == name).then(|| PathBuf::from(entry)))
}

/// Make each of `fixtures` and hand it on to the process `command` starts, which asks for it by the
/// same [`ensure_fixture`] and runs nothing for the answer. For a child whose processes are what
/// its verdict is about, where a build beside them has no place.
pub(crate) fn hand_on(command: &mut Command, fixtures: &[&str]) {
    let made = |name: &&str| format!("{name}\t{}", ensure_fixture(name).display());
    let made: Vec<String> = fixtures.iter().map(made).collect();
    command.env(MADE, made.join("\n"));
}

/// Make fixture `name` present in this tree: its products are linked at the tree paths their
/// resolvers read. Returns its store entry, or why it could not be made. Asked once per process
/// and name; a second caller waits for the first and gets its answer.
pub fn try_ensure_fixture(name: &str) -> Result<PathBuf, String> {
    try_ensure_fixture_with(name, &[])
}

/// [`try_ensure_fixture`] of the form `vars` names: each is set for the fixture's recipe and its
/// locate command, so one fixture keeps a product per form (a package built with a set of
/// features, `WZ_FIXTURE_FEATURES`). Asked once per process, name and form.
pub fn try_ensure_fixture_with(name: &str, vars: &[(&str, &str)]) -> Result<PathBuf, String> {
    let made = std::env::var(MADE).ok();
    if let Some(entry) = made_by_the_parent(made.as_deref(), name).filter(|_| vars.is_empty()) {
        return Ok(entry);
    }
    static ASKED: OnceLock<Mutex<HashMap<String, Result<PathBuf, String>>>> = OnceLock::new();
    let mut asked = ASKED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    asked
        .entry(request_key(name, vars))
        .or_insert_with(|| answer(ensure_command(&checkout_root(), name, vars)))
        .clone()
}

/// What tells two requests apart: the name and the form, in a spelling no name or form shares.
fn request_key(name: &str, vars: &[(&str, &str)]) -> String {
    let mut sorted = vars.to_vec();
    sorted.sort_unstable();
    let mut key = name.to_owned();
    for (var, value) in sorted {
        key.push('\0');
        key.push_str(var);
        key.push('=');
        key.push_str(value);
    }
    key
}

/// [`try_ensure_fixture`], and a test that cannot have its fixture fails with the reason.
pub fn ensure_fixture(name: &str) -> PathBuf {
    ensure_fixture_with(name, &[])
}

/// [`try_ensure_fixture_with`], and a test that cannot have its fixture fails with the reason.
pub fn ensure_fixture_with(name: &str, vars: &[(&str, &str)]) -> PathBuf {
    try_ensure_fixture_with(name, vars).unwrap_or_else(|why| {
        panic!(
            "the test fixture `{name}` {vars:?} (scripts/lib/fixtures.toml) could not be made: {why}"
        )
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

    /// Turned red by a fixture taken for another whose name begins as its own does.
    #[test]
    fn a_fixture_the_parent_made_is_found_by_its_whole_name() {
        let made = Some("tester-pico\t/store/a b\ntester\t/store/c");
        let found = |name: &str| made_by_the_parent(made, name);
        assert_eq!(found("tester"), Some(PathBuf::from("/store/c")));
        assert_eq!(found("tester-pico"), Some(PathBuf::from("/store/a b")));
        assert_eq!(found("test"), None);
        assert_eq!(made_by_the_parent(None, "tester"), None);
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
        let command = ensure_command(Path::new("/tree"), "zenoh-pico", &[]);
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

    #[test]
    fn the_command_sets_the_form_the_request_names() {
        let command = ensure_command(
            Path::new("/tree"),
            "wz-ap-demo",
            &[("WZ_FIXTURE_FEATURES", "a,b")],
        );
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(
            envs,
            [(
                std::ffi::OsStr::new("WZ_FIXTURE_FEATURES"),
                Some(std::ffi::OsStr::new("a,b"))
            )]
        );
    }

    #[test]
    fn two_forms_of_one_fixture_are_two_requests_and_one_form_is_one() {
        let a = request_key("wz-ap-demo", &[("WZ_FIXTURE_FEATURES", "a")]);
        assert_ne!(a, request_key("wz-ap-demo", &[]));
        assert_ne!(
            a,
            request_key("wz-ap-demo", &[("WZ_FIXTURE_FEATURES", "b")])
        );
        assert_eq!(
            request_key("x", &[("B", "2"), ("A", "1")]),
            request_key("x", &[("A", "1"), ("B", "2")])
        );
    }
}
