// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The share of the process pools this executable states before its first test, and the permits
//! that hold the tests running at once to it.
//!
//! The pools are the process's, and a program's first object reserves them for one program: its
//! `HELD_*` values and the sessions it opens. libtest runs the tests of this executable, each a
//! program of its own, on its threads in one process at once, so held to one program's share the
//! tests started together find a pool empty though none of them holds more than a program may. A
//! host that runs several programs in one process states their share itself, through the pools'
//! door, and runs no more of them at once than it stated: this harness reserves the share of as
//! many programs as the host runs threads in parallel before `main`, so before any test makes an
//! object, and each test runs while it holds one of as many permits ([`admit`]). The target
//! requires the door for that (`Cargo.toml`).
//!
//! The permits, not libtest's thread count, bound the programs running at once: a share sized by
//! the thread count a run names would grow with it past what the process is given beside the pools
//! (its threads, its memory), and a test would then be refused by how the tests started together
//! fall, a result that moves with the thread count. A test past the permits waits for one, so every
//! test runs among as many programs whatever the run names. Each test of `files/` opens with its
//! permit, and a test of this file refuses one that does not.
//!
//! A test that fails unwinds past the calls that close its sessions, so they stay open and hold
//! what they took of the share to the end of the process. Its place is not given back: the share is
//! reserved for a few such tests beside the programs running at once ([`SPARED`]), past them fewer
//! run at once among what is left, and each test after a failed one says which failed before it, so
//! an open refused for want of a session reads as theirs and not as a fault of its own.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use wz_capi_pico::object_pool::{
    zext_object_pool_counts_t, zext_object_pool_reserve, zext_object_pool_storage_size,
};
use wz_capi_pico::Z_OK;
use wz_session_core::caps;

/// How many programs the share was reserved for, as the reservation before `main` counted them.
static RESERVED_FOR: AtomicUsize = AtomicUsize::new(0);

/// How many programs this executable runs at once: as many as the host runs threads in parallel,
/// libtest's own count when a run names none; one at least.
fn programs() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// What one test's program holds of its samples, its replies or its queries at most: the channel of
/// sixteen the largest of them fills, the one handed to it while it is full and the one it took. The
/// share is memory taken whole, so it is not the build's count, which a host's pages alone hold.
const HELD_BY_A_PROGRAM: usize = 18;

/// The most queries one test of `files/` keeps at once past its program's own: the caches of
/// `advanced_subscriber_many_publishers` keep one of each publisher before they answer any, as many as
/// the gets a session has out. Beside the programs' share, not in it, so a host of few threads holds
/// them as one of many does.
pub(crate) const QUERIES_OF_ONE_TEST: usize = 300;

/// The payload bytes one test's program holds at most, which an open that states none asks: 256 blocks
/// of 64 bytes, 32 of 1,040 and 20 of the largest message with its key and its head.
const PAYLOAD_BY_A_PROGRAM: usize = {
    let batches = if caps::PICO_UNICAST_BATCH_BYTES < caps::PICO_MULTICAST_BATCH_BYTES {
        caps::PICO_MULTICAST_BATCH_BYTES
    } else {
        caps::PICO_UNICAST_BATCH_BYTES
    };
    let message = if caps::PICO_FRAG_MAX_BYTES < batches {
        batches
    } else {
        caps::PICO_FRAG_MAX_BYTES
    };
    256 * 64 + 32 * 1_040 + 20 * (message + caps::MAX_KEYEXPR_BYTES + 16).next_multiple_of(16)
};

/// What a program holds of a value whose count in the build is `build`: `whole` where that is the
/// default `host`, which a host's pages alone hold, and else the count the build states.
const fn of_a_program(build: usize, host: usize, whole: usize) -> usize {
    if build == host {
        whole
    } else {
        build
    }
}

/// The counts of `programs` programs, each holding what a program of the build is given where its
/// memory is taken whole: its `HELD_*` values ([`of_a_program`]), and `HELD_SESSIONS` sessions each holding the build's value of every
/// entity's limit, which the limits a session opens under hold it to.
fn share(programs: usize) -> zext_object_pool_counts_t {
    let each = |count: usize| count.saturating_mul(programs);
    zext_object_pool_counts_t {
        sessions: each(caps::HELD_SESSIONS),
        publishers: caps::MAX_PUBLISHERS,
        subscribers: caps::MAX_SUBSCRIPTIONS,
        queryables: caps::MAX_QUERYABLES,
        liveliness_tokens: caps::MAX_LOCAL_TOKENS,
        liveliness_subscribers: caps::MAX_LIVELINESS_SUBSCRIPTIONS,
        samples: each(of_a_program(caps::HELD_SAMPLES, 16_384, HELD_BY_A_PROGRAM)),
        replies: each(of_a_program(caps::HELD_REPLIES, 16_384, HELD_BY_A_PROGRAM)),
        queries: each(of_a_program(caps::HELD_QUERIES, 16_384, HELD_BY_A_PROGRAM)),
        configs: each(caps::HELD_CONFIGS),
        hellos: each(caps::HELD_HELLOS),
        queriers: caps::MAX_QUERIERS,
        keyexprs: caps::MAX_DECLARED_KEYEXPRS,
        encodings: each(caps::HELD_ENCODINGS),
        gets: caps::MAX_PENDING_QUERIES,
        matching_listeners: caps::MAX_MATCHING_LISTENERS,
        decl_watches: caps::MAX_DECL_WATCHES,
        transport_events_listeners: caps::MAX_TRANSPORT_EVENTS_LISTENERS,
        link_events_listeners: caps::MAX_LINK_EVENTS_LISTENERS,
        payload_bytes: each(of_a_program(
            caps::HELD_PAYLOAD_BYTES,
            64 << 20,
            PAYLOAD_BY_A_PROGRAM,
        )),
        // A token for each get the sessions hold pending, as the build's pools hold.
        cancellation_tokens: each(caps::HELD_SESSIONS.saturating_mul(caps::MAX_PENDING_QUERIES)),
        ..zext_object_pool_counts_t::default()
    }
}

/// The line each test of `files/` opens with, which holds its program's permit to its end.
const PERMIT_LINE: &str = "let _program = crate::programs::admit();";

/// How the line of a test that holds more sessions open at once than one program does opens and
/// ends: it names its sessions (`admit_sessions`) and holds the permits of as many programs.
const SESSIONS_PERMIT_LINE: (&str, &str) =
    ("let _program = crate::programs::admit_sessions(", ");");

/// The most sessions one test of `files/` holds open at once (`admit_sessions`): the share is
/// reserved for as many programs as that is beside those the host runs at once, so such a test
/// runs whatever the host's count.
const MOST_SESSIONS: usize = 7;

/// The programs the share is reserved for beside those the host runs at once: as many as tests may
/// fail, each keeping its place, before the tests after them run fewer at once. The pools' pages are
/// the process's once written, so a place no test fails into costs the room alone.
const SPARED: usize = 4;

/// The programs a test that holds `sessions` sessions open at once is: as many as hold them
/// (`HELD_SESSIONS` each), one at least.
const fn programs_of(sessions: usize) -> usize {
    let held = if caps::HELD_SESSIONS == 0 {
        1
    } else {
        caps::HELD_SESSIONS
    };
    let programs = sessions.div_ceil(held);
    if programs == 0 {
        1
    } else {
        programs
    }
}

/// The programs running at once, each holding a permit.
struct Gate {
    running: Mutex<Running>,
    freed: Condvar,
}

/// What a [`Gate`] counts.
struct Running {
    /// The places of the programs whose tests run now.
    places: usize,
    /// The places the tests that failed kept, whose sessions stay open.
    kept: usize,
    /// The tests that failed, by the names of the threads libtest ran them on.
    failed: Vec<String>,
}

impl Running {
    /// Whether `these` more programs run now, `programs` being how many run at once: while they fit
    /// beside those that run, and those and what the failed tests kept fit the share. Alone where
    /// that leaves too few, as no place comes back to wait for.
    const fn admits(&self, programs: usize, these: usize) -> bool {
        let running = self.places + these;
        self.places == 0 || (running <= programs && running + self.kept <= programs + SPARED)
    }
}

impl Gate {
    const fn new() -> Self {
        Self {
            running: Mutex::new(Running {
                places: 0,
                kept: 0,
                failed: Vec::new(),
            }),
            freed: Condvar::new(),
        }
    }

    /// What the gate counts. A test that panicked holding the lock left the counts as they were, so
    /// the lock is taken as it stands.
    fn running(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The permit of `these` programs, waited for while fewer than they of `programs` are free.
    fn admit(&self, programs: usize, these: usize) -> Permit<'_> {
        let mut running = self
            .freed
            .wait_while(self.running(), |running| !running.admits(programs, these))
            .unwrap_or_else(PoisonError::into_inner);
        running.places += these;
        Permit(self, these)
    }

    /// The permit of `these` programs, or none while fewer than they of `programs` are free.
    fn try_admit(&self, programs: usize, these: usize) -> Option<Permit<'_>> {
        let mut running = self.running();
        if !running.admits(programs, these) {
            return None;
        }
        running.places += these;
        Some(Permit(self, these))
    }

    /// What a test that runs now is told of the ones that failed before it, or nothing.
    fn told(&self) -> Option<String> {
        let running = self.running();
        (running.kept > 0).then(|| {
            format!(
                "{} of the share's programs are held by tests that failed before this one, whose \
                 sessions stay open; an open refused here for want of memory may be theirs: {}",
                running.kept,
                running.failed.join(", ")
            )
        })
    }
}

/// The places of a test's programs among those running at once, given back when it drops, and
/// kept by a test that fails ([`Running::kept`]).
#[must_use = "a program runs while it holds its permit"]
pub(crate) struct Permit<'gate>(&'gate Gate, usize);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut running = self.0.running();
        running.places -= self.1;
        if std::thread::panicking() {
            running.kept += self.1;
            let test = std::thread::current();
            let name = test.name().unwrap_or("a test of no name");
            running.failed.push(name.to_owned());
        }
        drop(running);
        // Every waiter: one that waits for more places than one may now find them.
        self.0.freed.notify_all();
    }
}

/// The permits of this executable's programs.
static GATE: Gate = Gate::new();

/// The permit a test holds while it runs, waited for while as many programs run as the share was
/// reserved for. Every test of `files/` opens with it (`PERMIT_LINE`).
pub(crate) fn admit() -> Permit<'static> {
    admit_programs(1)
}

/// The permit of a test that holds `sessions` sessions open at once, more than one program holds:
/// that of as many programs as hold them, so the programs beside it leave it their share. Refused
/// past `MOST_SESSIONS`, which the share was not reserved for. The other executable this file is
/// part of asks for none, nor does a build without the files that do.
#[allow(dead_code)]
pub(crate) fn admit_sessions(sessions: usize) -> Permit<'static> {
    assert!(
        sessions <= MOST_SESSIONS,
        "a test of {sessions} sessions at once is past the {MOST_SESSIONS} the share was reserved for"
    );
    admit_programs(programs_of(sessions))
}

/// The permit of `these` programs, waited for while fewer are free.
fn admit_programs(these: usize) -> Permit<'static> {
    let programs = RESERVED_FOR.load(Ordering::Acquire);
    assert!(
        programs > 0,
        "the share of the programs was not reserved before main"
    );
    // A library of one thread is entered by one program at a time.
    let at_once = if cfg!(feature = "single-thread") {
        1
    } else {
        programs
    };
    let permit = GATE.admit(at_once, these);
    if let Some(told) = GATE.told() {
        eprintln!("{told}");
    }
    permit
}

/// Reserve the share of the programs this executable runs at once. A refusal leaves every test
/// to fail on a pool it does not find, so it ends the process before any runs, with the code.
extern "C" fn reserve_the_programs_share() {
    let programs = programs().max(programs_of(MOST_SESSIONS));
    let mut counts = share(programs + SPARED);
    counts.queries = counts.queries.saturating_add(QUERIES_OF_ONE_TEST);
    // SAFETY: `counts` is a live struct of this build's size, `struct_size` first.
    let code = unsafe { zext_object_pool_reserve(&counts) };
    if code != Z_OK {
        eprintln!("the test harness could not reserve the share of its programs: {code}");
        std::process::abort();
    }
    RESERVED_FOR.store(programs, Ordering::Release);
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
static RESERVE_THE_PROGRAMS_SHARE: extern "C" fn() = reserve_the_programs_share;

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd",
    windows,
    target_os = "macos",
    target_os = "ios"
)))]
compile_error!("the test harness states its programs' share before main on this target only");

/// The share is the held values and sessions of one program times the programs, each session's
/// entities at the build's value, and the share of the programs this run declares makes pools.
/// Turned red by a held value or the sessions not multiplied by the programs, or an entity count
/// that is.
#[test]
fn the_share_is_one_programs_held_values_times_the_programs() {
    let one = share(1);
    assert_eq!(one.sessions, caps::HELD_SESSIONS);
    assert_eq!(one.configs, caps::HELD_CONFIGS);
    assert_eq!(
        one.samples,
        of_a_program(caps::HELD_SAMPLES, 16_384, HELD_BY_A_PROGRAM)
    );
    assert_eq!(
        one.payload_bytes,
        of_a_program(caps::HELD_PAYLOAD_BYTES, 64 << 20, PAYLOAD_BY_A_PROGRAM)
    );
    assert_eq!(of_a_program(800, 16_384, 18), 800, "a build's own count");
    assert_eq!(one.publishers, caps::MAX_PUBLISHERS);
    assert_eq!(one.subscribers, caps::MAX_SUBSCRIPTIONS);
    let three = share(3);
    let held = |counts: &zext_object_pool_counts_t| {
        [
            counts.sessions,
            counts.samples,
            counts.replies,
            counts.queries,
            counts.configs,
            counts.hellos,
            counts.encodings,
            counts.payload_bytes,
        ]
    };
    assert_eq!(held(&three), held(&one).map(|count| count * 3));
    let entities = |counts: &zext_object_pool_counts_t| {
        [
            counts.publishers,
            counts.subscribers,
            counts.queryables,
            counts.liveliness_tokens,
            counts.liveliness_subscribers,
            counts.queriers,
            counts.keyexprs,
            counts.gets,
            counts.matching_listeners,
            counts.decl_watches,
            counts.transport_events_listeners,
            counts.link_events_listeners,
        ]
    };
    assert_eq!(entities(&three), entities(&one));
    assert!(programs() >= 1);
    let mut bytes: usize = 0;
    // SAFETY: the counts are a live struct of this build's size, `bytes` a live word.
    let code = unsafe { zext_object_pool_storage_size(&share(programs()), &mut bytes) };
    assert_eq!(code, Z_OK);
    assert!(bytes > 0);
}

/// The permits let as many programs run as they are for and hold the one more back until one is
/// given back, a dropped permit giving its place to the next. Turned red by a gate that does not
/// count a permit it gives, or a drop that does not give its place back.
#[test]
fn the_permits_hold_the_programs_running_at_once_to_their_count() {
    let gate = Gate::new();
    let first = gate.admit(2, 1);
    let second = gate.try_admit(2, 1).expect("two programs run at once");
    assert!(gate.try_admit(2, 1).is_none(), "the one more is held back");
    drop(first);
    let third = gate
        .try_admit(2, 1)
        .expect("a permit given back is taken again");
    assert!(
        gate.try_admit(2, 1).is_none(),
        "and the count is reached again"
    );
    drop((second, third));
    assert_eq!(gate.running().places, 0, "every permit was given back");
    let waited = std::thread::scope(|scope| {
        let held = gate.admit(1, 1);
        let waiter = scope.spawn(|| drop(gate.admit(1, 1)));
        drop(held);
        waiter.join().is_ok()
    });
    assert!(
        waited,
        "a program waiting for a permit runs once one is given back"
    );
}

/// Fail a test of `these` programs under `gate`, on a thread named `name` as libtest names a test's.
fn fail(gate: &Gate, programs: usize, these: usize, name: &str) {
    std::thread::scope(|scope| {
        let failed = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn_scoped(scope, || {
                let _program = gate.admit(programs, these);
                panic!("a test that fails, as this one is asked to");
            })
            .expect("a test's thread")
            .join();
        assert!(failed.is_err(), "CONTROL: the test failed");
    });
}

/// A test that fails keeps its place, whose sessions stay open: the share's spare places take the
/// first ones, past them fewer programs run at once, and with none left each test runs alone and is
/// not waited for forever. The tests after it are told its name, and none is told anything before a
/// test fails. Turned red by a drop that gives a failed test's place back, which lets the tests
/// after it open past the share and be refused (`-78`), and fail for it in their turn.
#[test]
fn a_test_that_fails_keeps_its_place_and_the_tests_after_it_are_told() {
    let gate = Gate::new();
    drop(gate.admit(2, 1));
    assert_eq!(gate.told(), None, "no test failed");

    for at in 0..SPARED {
        fail(&gate, 2, 1, &format!("failed::{at}"));
    }
    {
        let running = gate.running();
        assert_eq!((running.places, running.kept), (0, SPARED));
    }
    let told = gate.told().expect("a test failed");
    for at in 0..SPARED {
        assert!(told.contains(&format!("failed::{at}")), "{told}");
    }
    let first = gate.admit(2, 1);
    let second = gate
        .try_admit(2, 1)
        .expect("the spare places hold the failed tests, and two programs run");
    assert!(gate.try_admit(2, 1).is_none(), "and no more than two");
    drop((first, second));

    fail(&gate, 2, 2, "failed::past");
    assert_eq!(gate.running().kept, SPARED + 2, "each place of the two");
    let alone = gate.admit(2, 1);
    assert!(
        gate.try_admit(2, 1).is_none(),
        "past the spare places a test runs alone"
    );
    drop(alone);
    assert!(
        gate.try_admit(2, 2).is_some(),
        "and one of two programs runs alone too, as no place comes back"
    );
}

/// A test of more sessions than one program holds is as many programs, and its permit holds their
/// places: it waits until that many are free and gives them all back. A test of a program's
/// sessions or none is one, and the share is reserved for the most sessions a test is admitted
/// for. Turned red by a permit of one place for a test of two programs' sessions, which then runs
/// beside programs that hold the share it needs and is refused a session (`-78`), or by a drop that
/// gives back one place of two.
#[test]
fn a_test_of_more_sessions_than_one_program_holds_their_programs_places() {
    assert_eq!(programs_of(0), 1);
    assert_eq!(programs_of(caps::HELD_SESSIONS), 1);
    assert_eq!(programs_of(caps::HELD_SESSIONS + 1), 2);
    assert!(
        RESERVED_FOR.load(Ordering::Acquire) >= programs_of(MOST_SESSIONS),
        "the share holds the most sessions a test is admitted for"
    );
    let gate = Gate::new();
    let one = gate.admit(3, 1);
    let two = gate.try_admit(3, 2).expect("two places of three are free");
    assert!(
        gate.try_admit(3, 1).is_none(),
        "no place is left beside them"
    );
    drop(one);
    assert!(gate.try_admit(3, 2).is_none(), "one place free is not two");
    drop(two);
    assert_eq!(
        gate.running().places,
        0,
        "both places of the two were given back"
    );
    let waited = std::thread::scope(|scope| {
        let held = gate.admit(2, 1);
        let waiter = scope.spawn(|| drop(gate.admit(2, 2)));
        drop(held);
        waiter.join().is_ok()
    });
    assert!(
        waited,
        "a test of two programs runs once two places are free"
    );
}

/// Every test of `files/` opens with its program's permit, so none runs past the share: a test
/// that holds none would run beside as many programs as libtest runs at once, and find a pool
/// empty by how they fall. Turned red by a test of `files/` whose first statement is neither
/// `PERMIT_LINE` nor a `SESSIONS_PERMIT_LINE`; a `use` declaration before it is an item and runs
/// nothing.
#[test]
fn every_test_of_the_files_opens_with_its_programs_permit() {
    let files = match env!("CARGO_CRATE_NAME") {
        "wz_capi_pico_it" => wz_codegen_build::data_dir("crates/wz-capi-pico/tests/it/files"),
        "wz_capi_pico_system" => {
            wz_codegen_build::data_dir("crates/wz-capi-pico/tests/system/files")
        }
        other => panic!("{other} is no test executable of this crate that shares its pools"),
    };
    let mut tests = 0usize;
    let mut without = Vec::new();
    for entry in std::fs::read_dir(&files).expect("the files of the executable") {
        let path = entry.expect("a file of the executable").path();
        if path.extension() != Some(std::ffi::OsStr::new("rs")) {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a file of the executable");
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for (at, line) in lines.iter().enumerate() {
            if *line != "#[test]" {
                continue;
            }
            tests += 1;
            let mut body = lines[at + 1..]
                .iter()
                .skip_while(|line| !line.starts_with("fn "))
                .skip(1)
                .copied();
            let first = loop {
                match body.next() {
                    Some("") => {}
                    // An item, which may span lines up to its `;`.
                    Some(line) if line.starts_with("use ") => {
                        let mut end = line;
                        while !end.ends_with(';') {
                            match body.next() {
                                Some(next) => end = next,
                                None => break,
                            }
                        }
                    }
                    other => break other,
                }
            };
            let (opens, closes) = SESSIONS_PERMIT_LINE;
            let permitted = first.is_some_and(|line| {
                line == PERMIT_LINE || (line.starts_with(opens) && line.ends_with(closes))
            });
            if !permitted {
                without.push(format!("{}:{}", path.display(), at + 1));
            }
        }
    }
    assert!(tests > 0, "CONTROL: the files hold tests");
    assert!(
        without.is_empty(),
        "tests that run without a program's permit: {without:?}"
    );
}
