// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The warnings and errors of the session's own work, and the warnings of its links, as a test
//! reads them off the library's log: one sink for the test binary, as a process installs one.

use wz_session_core::diag::{install, set_level, Level, Logger, Sink, LINK_TARGET, SESSION_TARGET};

std::thread_local! {
    /// Whether this thread asked for its warnings ([`keep`]): one that did not is kept none, as
    /// keeping one takes memory of the heap, which a test beside it may be counting.
    static KEEPS: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// The warnings of the session's own work this thread wrote since it last read them.
    static WARNED: core::cell::RefCell<Vec<String>> = const { core::cell::RefCell::new(Vec::new()) };
    /// The errors of the session's own work this thread wrote since it last read them.
    static ERRED: core::cell::RefCell<Vec<String>> = const { core::cell::RefCell::new(Vec::new()) };
    /// The warnings of the session's links this thread wrote since it last read them.
    static LINKS_WARNED: core::cell::RefCell<Vec<String>> =
        const { core::cell::RefCell::new(Vec::new()) };
}

/// Keeps each warning and each error for the thread that wrote it, apart, where that thread asked for
/// them: a simulated session is stepped by its test's thread alone, and the binary's other tests
/// write to the same sink.
struct ByThread;

impl ByThread {
    /// Keep the record for the thread that writes it, where that thread `asked`.
    fn keep_where(asked: bool, level: Level, target: &str, args: core::fmt::Arguments<'_>) {
        if !asked {
            return;
        }
        let kept = match (level, target) {
            (Level::Warn, SESSION_TARGET) => &WARNED,
            (Level::Error, SESSION_TARGET) => &ERRED,
            (Level::Warn, LINK_TARGET) => &LINKS_WARNED,
            _ => return,
        };
        kept.with(|kept| kept.borrow_mut().push(args.to_string()));
    }
}

impl Sink for ByThread {
    fn write(&self, level: Level, target: &str, args: core::fmt::Arguments<'_>) {
        Self::keep_where(KEEPS.get(), level, target, args);
    }

    fn flush(&self) {}
}

/// Have the warnings this thread writes from now on kept for it ([`take`]).
pub(super) fn keep() {
    KEEPS.set(true);
    static LOGGER: Logger<ByThread> = Logger::new(ByThread);
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        assert_eq!(install(&LOGGER), Ok(()));
        set_level(Some(Level::Warn));
    });
}

/// The warnings this thread wrote since it last asked.
#[cfg(any(
    feature = "query",
    feature = "liveliness",
    feature = "listen-in-background",
    wz_push_runs
))]
pub(super) fn take() -> Vec<String> {
    WARNED.take()
}

/// The errors this thread wrote since it last asked.
#[cfg(feature = "query")]
pub(super) fn take_errors() -> Vec<String> {
    ERRED.take()
}

/// The warnings of the session's links this thread wrote since it last asked.
#[cfg(any(feature = "push", feature = "query"))]
pub(super) fn take_of_links() -> Vec<String> {
    LINKS_WARNED.take()
}

/// How many messages the warnings of the session's links this thread wrote since it last asked say
/// never left as the session closed, or as the link ended where one `ended`, each of `least` bytes or
/// more.
#[cfg(all(
    feature = "app-transport",
    feature = "link-facts",
    feature = "listen",
    feature = "model",
    feature = "push"
))]
pub(super) fn never_left(least: usize, ended: bool) -> usize {
    left(least, ended).0
}

/// [`never_left`], and the bytes the same warnings say a stream took and its peer's host did not
/// acknowledge.
#[cfg(all(
    feature = "app-transport",
    feature = "link-facts",
    feature = "listen",
    feature = "model",
    feature = "push"
))]
pub(super) fn left(least: usize, ended: bool) -> (usize, usize) {
    let said = take_of_links();
    let taken = said
        .iter()
        .filter_map(|line| line.split_once(" bytes the stream took were not acknowledged"))
        .map(|(told, _)| {
            let bytes = told
                .rsplit(' ')
                .next()
                .and_then(|word| word.parse::<usize>().ok());
            bytes.unwrap_or_else(|| panic!("how many were not acknowledged: {told}"))
        });
    let unacknowledged = taken.sum::<usize>();
    let counts = said
        .iter()
        .filter_map(|line| line.split_once(" never left"));
    let never_left = counts
        .map(|(told, why)| {
            let mut numbers = told
                .split(' ')
                .filter_map(|word| word.parse::<usize>().ok());
            let count = numbers
                .next()
                .unwrap_or_else(|| panic!("how many never left: {told}"));
            let bytes = numbers.next().unwrap_or(0);
            assert!(bytes >= count * least, "the bytes of {count}: {told}");
            assert!(
                why.starts_with(": the close of their session ended first")
                    || (ended && why.starts_with(": their link ended first")),
                "why {told} never left{why}"
            );
            count
        })
        .sum();
    (never_left, unacknowledged)
}

/// A thread that asked for no warnings is kept none, though another test's thread installed the
/// sink. Turned red by a sink that keeps every thread's, whose text a test that counts what its own
/// thread takes of the heap would count.
#[test]
fn a_thread_that_did_not_ask_is_kept_no_warning() {
    let kept = |asked: bool| {
        for target in [SESSION_TARGET, LINK_TARGET] {
            ByThread::keep_where(asked, Level::Warn, target, format_args!("told"));
        }
        ByThread::keep_where(asked, Level::Error, SESSION_TARGET, format_args!("told"));
        [&WARNED, &ERRED, &LINKS_WARNED].map(|kept| kept.take().len())
    };
    assert_eq!(kept(false), [0; 3]);
    assert_eq!(kept(true), [1; 3], "CONTROL: a thread that asked");
}
