// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `c/probe.c` run on the clock, one subject a test. The probe says how long each of its waits
//! lasted and what it answered, by the clock it is on: those are the same on every host, so each
//! test holds the whole of what it printed.

use std::process::{Command, Output};

/// What `wz-test-clock probe SUBJECT` ended with.
fn on_the_clock(subject: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wz-test-clock"))
        .arg(concat!(env!("OUT_DIR"), "/probe"))
        .arg(subject)
        .output()
        .expect("the program runs")
}

/// What the probe printed of `subject`, a line each.
fn printed(subject: &str) -> Vec<String> {
    let Output {
        status,
        stdout,
        stderr,
    } = on_the_clock(subject);
    let stderr = String::from_utf8_lossy(&stderr);
    assert!(status.success(), "{subject}: {status}\n{stderr}");
    let stdout = String::from_utf8(stdout).expect("the probe prints text");
    stdout.lines().map(str::to_owned).collect()
}

/// Why `subject` was not run to its end.
fn unmeasured(subject: &str) -> String {
    let Output {
        status,
        stdout,
        stderr,
    } = on_the_clock(subject);
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    assert_eq!(status.code(), Some(125), "{subject}: {status}\n{stderr}");
    assert!(stdout.is_empty(), "the probe went on past it");
    stderr
}

/// Turned red by a sleep that ends at another time than its deadline.
#[test]
fn a_sleep_ends_at_its_deadline_to_the_nanosecond() {
    let told = [
        "nanosleep 0 - 3600000000000",
        // Its deadline is 5 ms after the start of the hour, so it is past.
        "clock_nanosleep 0 - 0",
        "usleep 0 - 1500000",
        "sleep 0 - 2000000000",
    ];
    assert_eq!(printed("sleeps"), told);
}

/// Turned red by a calendar that does not move with the clock.
#[test]
fn the_calendar_moves_with_the_clock() {
    let told = ["ahead 0", "time 86400", "gettimeofday 86400"];
    assert_eq!(printed("calendar"), told);
}

/// Turned red by a wait whose time came that leaves the answer of one that found something.
#[test]
fn a_wait_for_a_descriptor_ends_at_its_time_and_finds_nothing() {
    let told = [
        "poll 0 - 7000000",
        "revents 0",
        "ppoll 0 - 3000000",
        "select 0 - 9000000",
        "set 0 left 0",
        "epoll_wait 0 - 11000000",
        "ready 1 - 0",
    ];
    assert_eq!(printed("descriptors"), told);
}

/// Turned red by a condition variable's deadline read on the other of its two clocks, or a change
/// before it that does not wake the thread.
#[test]
fn a_wait_at_a_condition_variable_ends_at_its_deadline_or_the_change() {
    let of_a_clock = ["timed out 1 - 10000000", "changed 0 - 5000000"];
    let mut told = [of_a_clock, of_a_clock].concat();
    told.push("sem_timedwait -1 ETIMEDOUT 4000000");
    assert_eq!(printed("conditions"), told);
}

/// Turned red by a wait at a futex left to the kernel's clock, or a word that changed not told.
#[test]
fn a_wait_at_a_futex_by_the_system_calls_number_ends_at_its_deadline() {
    let told = [
        "relative -1 ETIMEDOUT 6000000",
        "absolute -1 ETIMEDOUT 8000000",
        "past -1 ETIMEDOUT 0",
        "moved on -1 EAGAIN 0",
    ];
    assert_eq!(printed("futexes"), told);
}

/// Turned red by two waits ended at once, whose threads the host's scheduler then orders.
#[test]
fn threads_go_on_in_the_order_of_their_deadlines() {
    let told = ["1", "2", "3", "4", "5", "6", "7", "8"];
    assert_eq!(printed("order"), told);
}

/// Turned red by a clock that moves while a thread runs: the work takes far longer than the 1 ms
/// the other thread waits.
#[test]
fn work_takes_no_time() {
    assert_eq!(printed("busy"), ["poll 1 - 0"]);
}

/// Turned red by a clock that stands for ever before a thread that reads it until its time is there,
/// or that moves for one while another thread works.
#[test]
fn a_thread_that_reads_the_time_until_it_is_there_waits_for_it() {
    assert_eq!(printed("spins"), ["spun 2000000", "worked 0"]);
}

/// Turned red by a socket's own time left to the kernel, or lost where the socket is duplicated.
#[test]
fn a_read_ends_at_the_time_its_socket_was_given() {
    let told = [
        "recv -1 EAGAIN 250000000",
        "a duplicate's read -1 EAGAIN 250000000",
        "at once -1 EAGAIN 0",
        "recvfrom 1 - 0",
        "accept -1 EAGAIN 30000000",
    ];
    assert_eq!(printed("read-times"), told);
}

/// Turned red by a clock that moves while octets are on their way between two processes, held back
/// by a host until its peer's has acknowledged others.
#[test]
fn an_exchange_with_another_process_takes_no_time() {
    let told = ["exchanges 0", "after its work 2 - 0"];
    assert_eq!(printed("peers"), told);
}

/// Turned red by a process that has ended, whose descriptors the kernel shows to nobody, read as one
/// that hides them.
#[test]
fn a_process_nobody_waited_for_yet_holds_nothing_up() {
    let told = ["exchanges 0", "after its work 2 - 0"];
    assert_eq!(printed("peers-beside-an-ended"), told);
}

/// Turned red by a child whose waits do not move its parent's clock.
#[test]
fn a_child_is_on_its_parents_clock() {
    let told = printed("child");
    let last = told.last().expect("the parent's line");
    assert_eq!(last, "child 0 3602001500000");
}

/// Turned red by a program that waits by a call the clock does not answer and is run on.
#[test]
fn a_call_the_clock_does_not_answer_ends_the_run_by_its_name() {
    let why = unmeasured("timer-descriptor");
    assert!(why.contains("the program calls timerfd_create"), "{why}");
    let why = unmeasured("send-time");
    assert!(why.contains("setsockopt(SO_SNDTIMEO)"), "{why}");
}

/// Turned red by a process whose waits the clock does not see and that is run beside the others.
#[test]
fn a_process_off_the_clock_ends_the_run() {
    let why = unmeasured("off-the-clock");
    assert!(why.contains("/probe is not on the clock"), "{why}");
}

/// Turned red by a process off the clock whose first thread has ended, and has no memory to look the
/// clock's library up in, taken for one that is on it: another of its threads still waits.
#[test]
fn a_process_off_the_clock_ends_the_run_by_any_thread_that_lives() {
    let why = unmeasured("off-the-clock-by-another-thread");
    assert!(why.contains("/probe is not on the clock"), "{why}");
}

/// Turned red by a process that lives and hides itself taken for one that is ending, which the clock
/// would wait for without end.
#[test]
fn a_process_that_hides_itself_ends_the_run() {
    let why = unmeasured("hides");
    assert!(
        why.contains(", of a process that lives: Permission denied"),
        "{why}"
    );
}

/// Turned red by a run that ends with another status than its program.
#[test]
fn a_run_ends_with_its_programs_status() {
    assert_eq!(on_the_clock("status").status.code(), Some(7));
    assert_eq!(on_the_clock("signal").status.code(), Some(128 + 6));
}
