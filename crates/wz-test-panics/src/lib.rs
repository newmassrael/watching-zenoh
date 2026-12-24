// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A panic on a thread that is no test's ends the test process, and says which thread it was.
//!
//! The harness judges a test by the thread it runs it on. A panic on any other thread, a reader the
//! library started or a worker of a runtime, ends that thread or that task alone: the test passes
//! unless it joins the thread and reads its end, and what the panic said goes where the output of
//! the test that first started the thread goes, which is thrown away once that test has passed. So
//! a library whose reader dies in every run reads as green.
//!
//! A test binary links this crate (`use wz_test_panics as _;` in its root) and calls nothing: the
//! loader installs a panic hook before `main`. A panic on a test's own thread goes to the hook that
//! was there, the harness's report of a failed test. One on another thread is written to the
//! process's stderr past the harness's capture, with the thread's name, its place and its
//! backtrace, and the process aborts there, with the state that panicked still on the stack.
//!
//! A test that has another thread panic on purpose says so on that thread ([`expected`]). One whose
//! program catches the panic says so too: the hook runs before the unwind, where nothing tells a
//! panic that will be caught from one that will not.
//!
//! The model checker's threads (`wz_host_sync`'s `model`) are the search's: it reports their panics
//! itself, as the failure of the run they are in.

use std::backtrace::Backtrace;
use std::cell::Cell;
use std::io::Write;
use std::marker::PhantomData;
use std::panic::PanicHookInfo;

thread_local! {
    /// How many [`Expected`] the thread holds.
    static EXPECTED: Cell<usize> = const { Cell::new(0) };
}

/// While it lives, a panic of the thread that made it is the test's own doing.
#[must_use = "the panic is expected for as long as this is held"]
pub struct Expected {
    /// The thread's, which another may not end.
    here: PhantomData<*const ()>,
}

/// Say on this thread that it is meant to panic, until what this answers is dropped.
pub fn expected() -> Expected {
    EXPECTED.with(|held| held.set(held.get() + 1));
    Expected { here: PhantomData }
}

impl Drop for Expected {
    fn drop(&mut self) {
        // A thread whose storage is gone has no count to take from.
        let _ = EXPECTED.try_with(|held| held.set(held.get() - 1));
    }
}

/// Whether a thread named `name` with the stack `stack` reads is one the harness runs a test on: its
/// main thread, or one named by the test's path. A test at a binary's root has a path of one word,
/// as another thread's name may be, so there the harness's own frame says it.
fn runs_a_test(name: Option<&str>, stack: impl FnOnce() -> String) -> bool {
    match name {
        None => false,
        Some("main") => true,
        Some(name) => name.contains("::") || stack().contains("test::run_test"),
    }
}

/// Report the panic past the harness's capture and end the process.
fn end(info: &PanicHookInfo<'_>, name: Option<&str>, stack: &Backtrace) -> ! {
    let said = format!(
        "thread '{}' is no test's and {info}\nThe process ends: no test would have reported it. A \
         thread meant to panic says so itself (wz_test_panics::expected).\n{stack}\n",
        name.unwrap_or("<unnamed>"),
    );
    // The handle's own write: only the print macros go to the harness's capture.
    let _ = std::io::stderr().write_all(said.as_bytes());
    std::process::abort()
}

extern "C" fn install() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name();
        let expected = EXPECTED.try_with(|held| held.get() > 0).unwrap_or(false);
        if expected || runs_a_test(name, || Backtrace::force_capture().to_string()) {
            before(info);
        } else {
            end(info, name, &Backtrace::force_capture());
        }
    }));
}

// Run by the loader before `main`, as the platform's C runtime runs its constructors.
#[used]
#[cfg_attr(
    any(target_os = "linux", target_os = "android", target_os = "freebsd"),
    link_section = ".init_array"
)]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
#[cfg_attr(
    any(target_os = "macos", target_os = "ios"),
    link_section = "__DATA,__mod_init_func"
)]
static INSTALL: extern "C" fn() = install;

/// At the crate's root, so its path is one word: the harness's frame alone tells its thread from
/// another's. Turned red by a judgement that reads the name alone, which ends this process.
#[cfg(test)]
#[test]
fn a_test_at_the_root_of_its_binary_panics_as_its_own() {
    let caught = std::panic::catch_unwind(|| panic!("a test's own panic"));
    assert!(caught.is_err());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The harness's threads are told from every other, and the stack is read only where the name
    /// does not say. Turned red by either form of a test's name taken for another thread's, or by
    /// an unnamed thread or a library's taken for a test's.
    #[test]
    fn a_thread_is_a_tests_by_its_name_or_the_harnesss_frame() {
        let unread = || -> String { panic!("the name says it") };
        assert!(runs_a_test(Some("main"), unread));
        assert!(runs_a_test(Some("files::reader::a_test"), unread));
        assert!(!runs_a_test(None, unread));
        let harness = || String::from("  12: test::run_test::{closure#0}\n");
        assert!(runs_a_test(Some("a_test"), harness));
        assert!(!runs_a_test(Some("rx-0"), || String::from(
            "  12: tokio::runtime::task\n"
        )));
    }

    /// Marks nest, and the thread is unmarked once the last is dropped. Turned red by a mark that
    /// clears the count.
    #[test]
    fn a_thread_expects_its_panic_until_its_last_mark_is_dropped() {
        let held = || EXPECTED.with(Cell::get);
        let outer = expected();
        drop(expected());
        assert_eq!(held(), 1);
        drop(outer);
        assert_eq!(held(), 0);
    }
}
