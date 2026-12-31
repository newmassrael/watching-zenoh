// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session core's diagnostics: the warnings an operator reads when a peer sends what the
//! session refuses or a bound turns out too small, and the debug notes of the scouting window.
//!
//! They are written with [`diag_error!`](crate::diag_error), [`diag_warn!`](crate::diag_warn),
//! [`diag_info!`](crate::diag_info) and [`diag_debug!`](crate::diag_debug), which take a format
//! string and its arguments, and a `target:` before them, as the `log` macros of the same levels
//! do. With the crate's `log` feature each writes a record of that level through the facade, with
//! its target or [`SESSION_TARGET`] and nothing else of where it was written, and the record
//! reaches whatever logger the program installed. Without it each compiles to nothing: no
//! record is built, no argument is formatted or evaluated and no logger is called, so a library that
//! installs no logger links neither the facade nor the formatting its records name, as zenoh-pico
//! compiles its log calls out unless a log level is selected when it is built.
//!
//! The choice is made once, here, by the crate that owns the calls; a crate above that wants the
//! records turns on `wz-session-core/log`, which is in the default features. The crates a library
//! without a logger links write their diagnostics with these macros too
//! (`wz_session_core::diag_warn!`), so the one feature decides for all of them, and
//! the gate `log_facade_gate` (`scripts/wz-verify.sh`) refuses a call of the facade past them.
//!
//! The state machines' runtime writes its records through the same facade under a target of its
//! own, which the `Logger` hands on as [`MACHINE_TARGET`] ([`told_target`]).
//!
//! A library that hands the records to its program installs the one sink of the process here
//! (`install`), a `Logger` over its own `Sink`, and sets the level below which a record is
//! refused before its message is formatted (`set_level`); it names no logging crate of its own.
//! What the sink holds is handed on at the points a thread holds nothing of the library
//! ([`flush`]), which the engines call at the end of their passes; without the `log` feature that
//! call is nothing.

// A core with no compare-and-swap takes portable-atomic's, as the `no_std` profile's other counts do.
#[cfg(all(feature = "log", not(feature = "no_std")))]
use core::sync::atomic::{AtomicU32, Ordering};
#[cfg(all(feature = "log", feature = "no_std"))]
use portable_atomic::{AtomicU32, Ordering};

/// The `log` facade, for the expansion of the diagnostic macros in a crate that does not name it.
#[cfg(feature = "log")]
#[doc(hidden)]
pub use log as __log;

/// A peer by its id in a record, as zenoh prints one, so a record of either end names the peer the
/// other end's records do; `none` where the handshake told of no id. Written through the core's one
/// writer of hexadecimal digits: a slice's `Debug` brings the formatter's builders into the library.
// Under the condition of its readers, the session's own modules and a group's: a build that reads a
// Close and runs no session names no peer.
#[cfg(any(
    all(
        any(feature = "codec-close", feature = "shared-key-ids"),
        feature = "storage-profile",
        feature = "session-unicast"
    ),
    all(feature = "group-key-form", feature = "session-multicast")
))]
pub(crate) struct PeerId<'a>(pub(crate) Option<&'a [u8]>);

#[cfg(any(
    all(
        any(feature = "codec-close", feature = "shared-key-ids"),
        feature = "storage-profile",
        feature = "session-unicast"
    ),
    all(feature = "group-key-form", feature = "session-multicast")
))]
impl core::fmt::Display for PeerId<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Some(zid) = self.0 else {
            return f.write_str("none");
        };
        let mut id = [0u8; 16];
        for (into, byte) in id.iter_mut().zip(zid) {
            *into = *byte;
        }
        f.write_str(crate::text_out::hexadecimal(
            u128::from_le_bytes(id),
            &mut [b'0'; 32],
        ))
    }
}

/// The target of the records of a link's end and of an endpoint that came to no link, with their
/// causes, and of a message that may not be dropped lost for its link's want of room, which a
/// program's sink may keep apart from the rest.
pub const LINK_TARGET: &str = "link";

/// The target of every diagnostic written without one: a record of the session's own work. A
/// diagnostic never takes its target from the module that wrote it, so a record names one of a
/// few words a program reads (this, [`LINK_TARGET`]) and no path of the library's crates.
pub const SESSION_TARGET: &str = "session";

/// The target of the records of the state machines that run a session's protocol: their steps, the
/// events that moved them and what they refused.
pub const MACHINE_TARGET: &str = "machine";

/// The target the state machines' runtime writes its records under, its logger's own name
/// (`vendor/sce/backends/rust/runtime/src/helpers/logger.rs` @ `target: "sce"`), which says how
/// the library is built rather than what a record is about.
const MACHINE_RUNTIME_TARGET: &str = "sce";

/// The target a program is told for `target`: the state machines' runtime's own name as
/// [`MACHINE_TARGET`], every other target as it is. A logger hands each record on under it, and a
/// filter a program states reads its words through it, so a filter written for the runtime's name
/// admits the records it admitted before.
pub fn told_target(target: &str) -> &str {
    if target == MACHINE_RUNTIME_TARGET {
        MACHINE_TARGET
    } else {
        target
    }
}

/// How serious a diagnostic is, the most serious first: the levels of the macros above, and the
/// facade's, which they are handed to.
#[cfg(feature = "log")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// [`diag_error!`](crate::diag_error).
    Error = 1,
    /// [`diag_warn!`](crate::diag_warn).
    Warn = 2,
    /// [`diag_info!`](crate::diag_info).
    Info = 3,
    /// [`diag_debug!`](crate::diag_debug).
    Debug = 4,
    /// The statechart runtime's finest records, which no macro here writes.
    Trace = 5,
}

#[cfg(feature = "log")]
impl Level {
    /// The level of a record the facade hands on.
    fn of(level: log::Level) -> Self {
        match level {
            log::Level::Error => Self::Error,
            log::Level::Warn => Self::Warn,
            log::Level::Info => Self::Info,
            log::Level::Debug => Self::Debug,
            log::Level::Trace => Self::Trace,
        }
    }

    /// The facade's bound that refuses every record less serious than this level.
    #[cfg(target_has_atomic = "ptr")]
    fn filter(self) -> log::LevelFilter {
        match self {
            Self::Error => log::LevelFilter::Error,
            Self::Warn => log::LevelFilter::Warn,
            Self::Info => log::LevelFilter::Info,
            Self::Debug => log::LevelFilter::Debug,
            Self::Trace => log::LevelFilter::Trace,
        }
    }
}

/// Where the records of the process go once a library installed it ([`install`]).
#[cfg(feature = "log")]
pub trait Sink: Send + Sync {
    /// A record at `level` from `target`, its message `args`. Called on the thread that wrote the
    /// diagnostic, under whatever that thread holds, an engine's locks among them: a sink keeps the
    /// record and hands it on later ([`Self::flush`]), and neither blocks nor calls the library.
    fn write(&self, level: Level, target: &str, args: core::fmt::Arguments<'_>);

    /// Hand on what was written: called where the calling thread holds nothing of the library.
    fn flush(&self);
}

/// The process's logger over a [`Sink`]: what [`install`] hands the facade, held in a `static` of
/// the library that installs it.
#[cfg(feature = "log")]
pub struct Logger<S>(S);

#[cfg(feature = "log")]
impl<S> Logger<S> {
    /// The logger over `sink`.
    pub const fn new(sink: S) -> Self {
        Self(sink)
    }

    /// The sink the logger hands its records to.
    pub fn sink(&self) -> &S {
        &self.0
    }
}

// The level is the facade's bound, which its macros read before they format anything, so a record
// that reaches the logger is one to keep.
#[cfg(feature = "log")]
impl<S: Sink> log::Log for Logger<S> {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record<'_>) {
        self.0.write(
            Level::of(record.level()),
            told_target(record.target()),
            *record.args(),
        );
    }

    fn flush(&self) {
        self.0.flush();
    }
}

/// Why [`install`] installed nothing: the process's logger is installed already, and stays its
/// logger for as long as the process runs.
#[cfg(feature = "log")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installed;

/// Make `logger` the process's: every diagnostic from here on reaches its sink, at the level
/// [`set_level`] sets. Once a process; a second install is refused with [`Installed`]. Only where
/// the target compares and swaps a pointer, which the facade's one logger is held by.
#[cfg(all(feature = "log", target_has_atomic = "ptr"))]
pub fn install<S: Sink>(logger: &'static Logger<S>) -> Result<(), Installed> {
    log::set_logger(logger).map_err(|_| Installed)?;
    SINK_INSTALLED.store(true, core::sync::atomic::Ordering::Release);
    Ok(())
}

/// Whether [`install`] made a sink's logger the process's: what [`flush`] asks, so a process with no
/// sink, as most have, calls no logger at the end of each pass.
#[cfg(all(feature = "log", target_has_atomic = "ptr"))]
static SINK_INSTALLED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Refuse every record less serious than `level`, and every record with `None`, before its
/// message is formatted: one comparison where the diagnostic is written.
#[cfg(all(feature = "log", target_has_atomic = "ptr"))]
pub fn set_level(level: Option<Level>) {
    log::set_max_level(level.map_or(log::LevelFilter::Off, Level::filter));
}

/// The least serious level a record is kept at ([`set_level`]); `None` while every record is
/// refused, which is how a process starts.
#[cfg(feature = "log")]
pub fn level() -> Option<Level> {
    log::max_level().to_level().map(Level::of)
}

/// Hand one record to the process's logger: what a diagnostic expands to once its level is kept.
/// The record carries its target alone: no module path, source file or line of the call is
/// named, so none is held by the image that writes it.
// Out of line: the record the facade reads would otherwise be built in the frame of each function
// that writes a diagnostic, under whatever that function calls, whether or not one is written.
#[cfg(feature = "log")]
#[doc(hidden)]
#[cold]
#[inline(never)]
pub fn __write(level: log::Level, target: &str, args: core::fmt::Arguments<'_>) {
    log::logger().log(
        &log::Record::builder()
            .level(level)
            .target(target)
            .args(args)
            .build(),
    );
}

/// The expansion of a diagnostic with the `log` feature: the level is compared with the facade's
/// bounds before any argument is evaluated, and a record kept is written with its target, or with
/// [`SESSION_TARGET`] when the call names none.
#[cfg(feature = "log")]
#[doc(hidden)]
#[macro_export]
macro_rules! __diag_log {
    (@at $level:expr, target: $target:expr, $($arg:tt)+) => {{
        let level: $crate::diag::__log::Level = $level;
        if level <= $crate::diag::__log::STATIC_MAX_LEVEL
            && level <= $crate::diag::__log::max_level()
        {
            $crate::diag::__write(level, $target, ::core::format_args!($($arg)+));
        }
    }};
    ($level:ident, target: $target:expr, $($arg:tt)+) => {
        $crate::__diag_log!(@at $crate::diag::__log::Level::$level, target: $target, $($arg)+)
    };
    ($level:ident, $($arg:tt)+) => {
        $crate::__diag_log!($level, target: $crate::diag::SESSION_TARGET, $($arg)+)
    };
}

/// Hand on what the process's sink holds (`Sink::flush`): called by an engine where its thread
/// holds nothing of the library. Nothing without the `log` feature, or before a sink is installed.
#[inline]
pub fn flush() {
    #[cfg(all(feature = "log", target_has_atomic = "ptr"))]
    if SINK_INSTALLED.load(core::sync::atomic::Ordering::Acquire) {
        core::hint::cold_path();
        log::logger().flush();
    }
}

/// The expansion of a diagnostic without the `log` feature: nothing runs, but the format string
/// and its arguments are still checked by the compiler, in a branch that is never taken, so a call
/// that names a variable keeps it used in either build. A `target:` is checked the same way.
#[cfg(not(feature = "log"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __diag_unused {
    (target: $target:expr, $($arg:tt)+) => {
        if false {
            let _ = $target;
            let _ = ::core::format_args!($($arg)+);
        }
    };
    ($($arg:tt)+) => {
        if false {
            let _ = ::core::format_args!($($arg)+);
        }
    };
}

/// An error: `error` through the facade with the `log` feature, nothing without it.
#[cfg(feature = "log")]
#[macro_export]
macro_rules! diag_error {
    ($($arg:tt)+) => {
        $crate::__diag_log!(Error, $($arg)+)
    };
}

/// An error: `error` through the facade with the `log` feature, nothing without it, its format
/// checked as [`diag_warn!`](crate::diag_warn)'s is.
#[cfg(not(feature = "log"))]
#[macro_export]
macro_rules! diag_error {
    ($($arg:tt)+) => {
        $crate::__diag_unused!($($arg)+)
    };
}

/// An error where `error` holds and a warning where not, read as the record is written: one call
/// of the facade for a record of either level, with the `log` feature; nothing without it.
#[cfg(feature = "log")]
#[macro_export]
macro_rules! diag_error_or_warn {
    ($error:expr, target: $target:expr, $($arg:tt)+) => {
        $crate::__diag_log!(
            @at if $error {
                $crate::diag::__log::Level::Error
            } else {
                $crate::diag::__log::Level::Warn
            },
            target: $target,
            $($arg)+
        )
    };
    ($error:expr, $($arg:tt)+) => {
        $crate::diag_error_or_warn!($error, target: $crate::diag::SESSION_TARGET, $($arg)+)
    };
}

/// An error where `error` holds and a warning where not: nothing without the `log` feature, its
/// condition and format checked as [`diag_warn!`](crate::diag_warn)'s are.
#[cfg(not(feature = "log"))]
#[macro_export]
macro_rules! diag_error_or_warn {
    ($error:expr, $($arg:tt)+) => {{
        let _: bool = $error;
        $crate::__diag_unused!($($arg)+)
    }};
}

/// A warning: `warn` through the facade with the `log` feature, nothing without it.
#[cfg(feature = "log")]
#[macro_export]
macro_rules! diag_warn {
    ($($arg:tt)+) => {
        $crate::__diag_log!(Warn, $($arg)+)
    };
}

/// A warning: `warn` through the facade with the `log` feature, nothing without it. The format
/// string and its arguments are still checked by the compiler, in a branch that is never taken,
/// so a call that names a variable keeps it used in either build.
#[cfg(not(feature = "log"))]
#[macro_export]
macro_rules! diag_warn {
    ($($arg:tt)+) => {
        $crate::__diag_unused!($($arg)+)
    };
}

/// A note of what a node holds: `info` through the facade with the `log` feature, nothing without it.
#[cfg(feature = "log")]
#[macro_export]
macro_rules! diag_info {
    ($($arg:tt)+) => {
        $crate::__diag_log!(Info, $($arg)+)
    };
}

/// A note of what a node holds: `info` through the facade with the `log` feature, nothing without it,
/// its format checked as [`diag_warn!`](crate::diag_warn)'s is.
#[cfg(not(feature = "log"))]
#[macro_export]
macro_rules! diag_info {
    ($($arg:tt)+) => {
        $crate::__diag_unused!($($arg)+)
    };
}

/// A debug note: `debug` through the facade with the `log` feature, nothing without it.
#[cfg(feature = "log")]
#[macro_export]
macro_rules! diag_debug {
    ($($arg:tt)+) => {
        $crate::__diag_log!(Debug, $($arg)+)
    };
}

/// A debug note: `debug` through the facade with the `log` feature, nothing without it, its format
/// checked as [`diag_warn!`](crate::diag_warn)'s is.
#[cfg(not(feature = "log"))]
#[macro_export]
macro_rules! diag_debug {
    ($($arg:tt)+) => {
        $crate::__diag_unused!($($arg)+)
    };
}

/// Whether the build writes records at all: what a caller asks before it looks for what one would say.
pub const WRITES: bool = cfg!(feature = "log");

/// A count of what a bound turned out too small for, told to the log at the first and at each
/// doubling, so a program that goes on past the bound does not fill the log. All zeroes count
/// nothing, and a build without the `log` feature keeps no count.
#[derive(Debug, Default)]
pub struct Doublings {
    #[cfg(feature = "log")]
    count: u32,
}

impl Doublings {
    /// Whether the build's log is told of any.
    pub const TELLS: bool = WRITES;

    /// Nothing counted.
    pub const fn new() -> Self {
        Self {
            #[cfg(feature = "log")]
            count: 0,
        }
    }

    /// Count one more, and answer how many were, itself among them, where the log is to be told.
    pub fn count(&mut self) -> Option<u32> {
        #[cfg(feature = "log")]
        {
            self.count = self.count.saturating_add(1);
            self.count.is_power_of_two().then_some(self.count)
        }
        #[cfg(not(feature = "log"))]
        None
    }
}

/// [`Doublings`] counted by threads that hold nothing in common.
#[derive(Debug, Default)]
pub struct SharedDoublings {
    #[cfg(feature = "log")]
    count: AtomicU32,
}

impl SharedDoublings {
    /// Nothing counted.
    pub const fn new() -> Self {
        Self {
            #[cfg(feature = "log")]
            count: AtomicU32::new(0),
        }
    }

    /// Count one more, and answer how many were, itself among them, where the log is to be told: the
    /// count goes round once it is full.
    pub fn count(&self) -> Option<u32> {
        #[cfg(feature = "log")]
        {
            let so_far = self.count.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            so_far.is_power_of_two().then_some(so_far)
        }
        #[cfg(not(feature = "log"))]
        None
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    /// A count is told at the first and at each doubling, one thread's and one threads share alike,
    /// and never in a build with no log. Turned red by a count that tells of each, or of none.
    #[test]
    fn a_count_is_told_at_each_doubling() {
        let mut count = super::Doublings::new();
        let told: alloc::vec::Vec<u32> = (0..9).filter_map(|_| count.count()).collect();
        let doubled: &[u32] = if super::Doublings::TELLS {
            &[1, 2, 4, 8]
        } else {
            &[]
        };
        assert_eq!(told, doubled);
        let shared = super::SharedDoublings::new();
        let told: alloc::vec::Vec<u32> = (0..9).filter_map(|_| shared.count()).collect();
        assert_eq!(told, doubled, "shared");
    }

    /// Counts the times it is formatted, so a test can tell whether a diagnostic formatted it.
    struct Counted<'a>(&'a Cell<u32>);

    impl core::fmt::Display for Counted<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            self.0.set(self.0.get() + 1);
            f.write_str("counted")
        }
    }

    /// A peer is named by its id's digits from the high end, no zero before them, whether or not the
    /// wire form ends in zero bytes, and a peer of no known id by `none`. Turned red by digits in
    /// the order of the bytes, or by an absent id written as an empty text.
    #[cfg(all(
        feature = "codec-close",
        feature = "storage-profile",
        feature = "session-unicast"
    ))]
    #[test]
    fn a_peer_is_named_as_zenoh_prints_its_id() {
        let text = |zid: Option<&[u8]>| alloc::format!("{}", super::PeerId(zid));
        assert_eq!(text(Some(&[0xab, 0x0c])), "cab");
        assert_eq!(text(Some(&[0xab, 0x0c, 0x00])), "cab");
        assert_eq!(text(Some(&[0x11; 16])), "1".repeat(32));
        assert_eq!(text(None), "none");
    }

    /// Both macros take a format string with inline and positional arguments, stand where a
    /// statement or a match arm's value of type `()` does, and borrow their arguments rather than
    /// taking them.
    #[test]
    fn a_diagnostic_borrows_its_arguments_and_is_a_statement() {
        let attempted = 9000usize;
        let name = alloc::string::String::from("demo/doc");
        crate::diag_warn!("{attempted} bytes past {}", name.len());
        let outcome: Result<(), ()> = Ok(());
        match outcome {
            Ok(()) => crate::diag_debug!("{name}: {}", attempted),
            Err(()) => crate::diag_warn!("refused"),
        }
        assert_eq!(name, "demo/doc", "the argument is still the caller's");
    }

    /// Every level takes a `target:` before its format string, as the `log` macros do, and stands
    /// where a statement or a match arm's value of type `()` does, borrowing its arguments.
    #[test]
    fn every_level_takes_a_target_and_is_a_statement() {
        let node = alloc::string::String::from("node");
        let held = 3u32;
        crate::diag_error!(target: "wz::test", "{node} lost {held}");
        crate::diag_warn!(target: "wz::test", "{node}");
        crate::diag_info!("{node} holds {held}");
        crate::diag_debug!(target: "wz::test", "{}", held);
        let outcome: Result<(), ()> = Err(());
        match outcome {
            Ok(()) => crate::diag_info!(target: "wz::test", "{held}"),
            Err(()) => crate::diag_error!("refused {node}"),
        }
        assert_eq!(node, "node", "the argument is still the caller's");
    }

    /// The state machines' runtime's own name is told as `machine`, and every other target as it
    /// is. Turned red by a record handed on under the runtime's name, or by another target renamed.
    #[test]
    fn the_state_machines_records_are_told_under_machine() {
        use crate::diag::{told_target, LINK_TARGET, MACHINE_TARGET, SESSION_TARGET};
        assert_eq!(MACHINE_TARGET, "machine");
        assert_eq!(told_target("sce"), MACHINE_TARGET);
        assert_eq!(told_target(MACHINE_TARGET), MACHINE_TARGET);
        assert_eq!(told_target(SESSION_TARGET), SESSION_TARGET);
        assert_eq!(told_target(LINK_TARGET), LINK_TARGET);
        assert_eq!(told_target("sce::x"), "sce::x");
        assert_eq!(told_target("wz::test"), "wz::test");
    }

    /// Without the `log` feature a diagnostic neither evaluates nor formats its arguments.
    #[cfg(not(feature = "log"))]
    #[test]
    fn without_the_log_feature_nothing_is_evaluated_or_formatted() {
        let formatted = Cell::new(0);
        let evaluated = Cell::new(0);
        let touch = || {
            evaluated.set(evaluated.get() + 1);
            Counted(&formatted)
        };
        crate::diag_warn!("{}", touch());
        crate::diag_debug!("{}", touch());
        crate::diag_error!("{}", touch());
        crate::diag_info!(target: "wz::test", "{}", touch());
        assert_eq!(evaluated.get(), 0);
        assert_eq!(formatted.get(), 0);
    }

    /// A record at or above the level reaches the installed sink with its level, its target and its
    /// message; one below it, and every one once the level is `None`, is refused before its
    /// arguments are formatted; a flush reaches the sink; a second install is refused. One test, as
    /// the logger and its level are the process's. Turned red by a level read the wrong way round, a
    /// record handed on with another's target or level, a record without a target handed on with
    /// its module's path, or a flush that stops short of the sink.
    #[cfg(all(feature = "log", target_has_atomic = "ptr"))]
    #[test]
    fn the_installed_sink_is_handed_what_its_level_keeps() {
        extern crate std;
        use core::sync::atomic::{AtomicU32, Ordering};
        use std::string::String;
        use std::sync::{Mutex, Once};
        use std::vec::Vec;

        // The target this test writes to: the binary's other tests write to others, which the sink
        // leaves out.
        const TARGET: &str = "wz::diag::sink-test";

        struct Kept {
            records: Mutex<Vec<(crate::diag::Level, String)>>,
            links: Mutex<Vec<String>>,
            sessions: Mutex<Vec<String>>,
            flushes: AtomicU32,
        }

        impl crate::diag::Sink for Kept {
            fn write(
                &self,
                level: crate::diag::Level,
                target: &str,
                args: core::fmt::Arguments<'_>,
            ) {
                if target == TARGET {
                    if let Ok(mut records) = self.records.lock() {
                        records.push((level, std::format!("{args}")));
                    }
                } else if target == crate::diag::LINK_TARGET {
                    if let Ok(mut links) = self.links.lock() {
                        links.push(std::format!("{args}"));
                    }
                } else if target == crate::diag::SESSION_TARGET {
                    if let Ok(mut sessions) = self.sessions.lock() {
                        sessions.push(std::format!("{args}"));
                    }
                }
            }

            fn flush(&self) {
                self.flushes.fetch_add(1, Ordering::SeqCst);
            }
        }

        static LOGGER: crate::diag::Logger<Kept> = crate::diag::Logger::new(Kept {
            records: Mutex::new(Vec::new()),
            links: Mutex::new(Vec::new()),
            sessions: Mutex::new(Vec::new()),
            flushes: AtomicU32::new(0),
        });
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            assert_eq!(crate::diag::install(&LOGGER), Ok(()), "the first install");
        });
        assert_eq!(
            crate::diag::install(&LOGGER),
            Err(crate::diag::Installed),
            "the logger is the process's once installed"
        );
        let kept = || {
            LOGGER
                .sink()
                .records
                .lock()
                .map(|r| r.clone())
                .unwrap_or_default()
        };

        crate::diag::set_level(Some(crate::diag::Level::Warn));
        assert_eq!(crate::diag::level(), Some(crate::diag::Level::Warn));
        let formatted = Cell::new(0);
        crate::diag_warn!(target: TARGET, "lost {}", 3);
        crate::diag_debug!(target: TARGET, "{}", Counted(&formatted));
        crate::diag_error!(target: TARGET, "ended {}", "now");
        crate::diag_error_or_warn!(true, target: TARGET, "named no {}", "kind");
        crate::diag_error_or_warn!(false, target: TARGET, "not read {}", 7);
        assert_eq!(
            formatted.get(),
            0,
            "a record below the level is not formatted"
        );
        assert_eq!(
            kept(),
            [
                (crate::diag::Level::Warn, String::from("lost 3")),
                (crate::diag::Level::Error, String::from("ended now")),
                (crate::diag::Level::Error, String::from("named no kind")),
                (crate::diag::Level::Warn, String::from("not read 7")),
            ]
        );

        // An endpoint that came to no link is told of where the face's place keeps it, named by its
        // row; a lost link is not, as its end was told of with its cause. The row is one no other
        // test of the binary names, as they write to the same sink.
        let mut up = crate::face_table::FaceUp::default();
        let endpoint = crate::transport_refusal::EndpointAt::Dial(40961);
        up.keep(endpoint, crate::transport_refusal::Refusal::NoAnswerInTime);
        up.keep(endpoint, crate::transport_refusal::Refusal::LinkLost);
        let links = LOGGER
            .sink()
            .links
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default();
        let told: Vec<&String> = links.iter().filter(|l| l.contains("40961")).collect();
        assert_eq!(told, ["dial 40961: no_answer_in_time"]);

        // A diagnostic that names no target is the session's, never the module that wrote it.
        crate::diag_warn!("an untargeted record {}", 7177);
        let sessions = LOGGER
            .sink()
            .sessions
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        assert!(
            sessions.iter().any(|s| s == "an untargeted record 7177"),
            "{sessions:?}"
        );

        let before = LOGGER.sink().flushes.load(Ordering::SeqCst);
        crate::diag::flush();
        assert!(
            LOGGER.sink().flushes.load(Ordering::SeqCst) > before,
            "the flush reached the sink"
        );

        crate::diag::set_level(None);
        assert_eq!(crate::diag::level(), None);
        crate::diag_error!(target: TARGET, "{}", Counted(&formatted));
        assert_eq!(formatted.get(), 0, "no record is formatted at no level");
        assert_eq!(kept().len(), 4, "and none is kept");
    }

    /// With the `log` feature and no level enabled, the facade's own check stands before the
    /// arguments: they are neither evaluated nor formatted, which is what a library whose host
    /// installed no logger pays.
    #[cfg(feature = "log")]
    #[test]
    fn with_the_log_feature_a_disabled_level_formats_nothing() {
        if log::log_enabled!(log::Level::Debug) {
            // A logger of this test binary turned the level on; the property is about one that
            // did not, so there is nothing to read here.
            return;
        }
        let formatted = Cell::new(0);
        crate::diag_debug!("{}", Counted(&formatted));
        assert_eq!(formatted.get(), 0);
    }
}
