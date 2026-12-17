// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The warnings and errors of the session's own work, as a test reads them off the library's log:
//! one sink for the test binary, as a process installs one.

use wz_session_core::diag::{install, set_level, Level, Logger, Sink, SESSION_TARGET};

std::thread_local! {
    /// The warnings of the session's own work this thread wrote since it last read them.
    static WARNED: core::cell::RefCell<Vec<String>> = const { core::cell::RefCell::new(Vec::new()) };
    /// The errors of the session's own work this thread wrote since it last read them.
    static ERRED: core::cell::RefCell<Vec<String>> = const { core::cell::RefCell::new(Vec::new()) };
}

/// Keeps each warning and each error for the thread that wrote it, apart: a simulated session is stepped by its
/// test's thread alone, and the binary's other tests write to the same sink.
struct ByThread;

impl Sink for ByThread {
    fn write(&self, level: Level, target: &str, args: core::fmt::Arguments<'_>) {
        let kept = match (level, target) {
            (Level::Warn, SESSION_TARGET) => &WARNED,
            (Level::Error, SESSION_TARGET) => &ERRED,
            _ => return,
        };
        kept.with(|kept| kept.borrow_mut().push(args.to_string()));
    }

    fn flush(&self) {}
}

/// Have the warnings of the process reach the thread that writes them ([`take`]).
pub(super) fn keep() {
    static LOGGER: Logger<ByThread> = Logger::new(ByThread);
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        assert_eq!(install(&LOGGER), Ok(()));
        set_level(Some(Level::Warn));
    });
}

/// The warnings this thread wrote since it last asked.
pub(super) fn take() -> Vec<String> {
    WARNED.take()
}

/// The errors this thread wrote since it last asked.
#[cfg(feature = "query")]
pub(super) fn take_errors() -> Vec<String> {
    ERRED.take()
}
