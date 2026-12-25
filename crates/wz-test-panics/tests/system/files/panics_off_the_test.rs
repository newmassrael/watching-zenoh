// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a panic off the test's thread does to a test process (`wz_test_panics`), read off child runs
//! of this binary, since the end is the process's.

use std::os::unix::process::ExitStatusExt;

use wz_host_test_support::child_test;

/// Set by the parent of a child run; a run of the ignored tests that does not set it runs nothing.
const CHILD: &str = "WZ_TEST_PANICS_CHILD";

/// The signal an abort ends a process with on every unix host.
const SIGABRT: i32 = 6;

/// What the child's thread says as it panics.
const SAID: &str = "a reader of the library's is gone";

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// Panic on a thread named as a library's reader, whose end nobody reads.
fn a_reader_panics(expected: bool) {
    let reader = std::thread::Builder::new()
        .name(String::from("rx-0"))
        .spawn(move || {
            let _expected = expected.then(wz_test_panics::expected);
            panic!("{SAID}");
        })
        .expect("a thread of the host");
    let _ = reader.join();
}

#[test]
#[ignore = "the child run of a_panic_of_a_librarys_thread_ends_the_test_process"]
fn a_reader_panics_child() {
    if is_child() {
        a_reader_panics(false);
    }
}

#[test]
#[ignore = "the child run of a_panic_a_thread_expects_leaves_the_test_process"]
fn a_reader_panics_on_purpose_child() {
    if is_child() {
        a_reader_panics(true);
    }
}

/// A test that passes though a thread of its library's panicked ends its process instead, which
/// says the thread, what it panicked with and where. Turned red by a binary the hook is not
/// installed in, whose child passes.
#[test]
fn a_panic_of_a_librarys_thread_ends_the_test_process() {
    let ran = child_test("files::panics_off_the_test::a_reader_panics_child")
        .env(CHILD, "1")
        .output()
        .expect("the child run starts");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.signal(), Some(SIGABRT), "aborted: {said}");
    assert!(said.contains("thread 'rx-0' is no test's"), "{said}");
    assert!(said.contains(SAID), "{said}");
    assert!(said.contains(file!()), "the place: {said}");
}

/// A thread that says its panic is expected leaves the process to go on, and the panic is reported
/// as any thread's is. Turned red by a hook that reads no mark.
#[test]
fn a_panic_a_thread_expects_leaves_the_test_process() {
    let ran = child_test("files::panics_off_the_test::a_reader_panics_on_purpose_child")
        .env(CHILD, "1")
        .output()
        .expect("the child run starts");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "the child run passed: {said}");
    assert!(said.contains(SAID), "CONTROL: its thread panicked: {said}");
}
