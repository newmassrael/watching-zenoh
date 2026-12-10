// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zc_init_log_from_env_or` — logging init, and the rest of zenoh-c's logging doors.
//!
//! Every upstream example calls it FIRST, which is exactly why it is in this
//! slice: a symbol nothing in wz needed is still a symbol the program links
//! against, and a missing one is a link error before a single wire byte moves.
//! It is the clearest single instance of why the corpus had to be upstream's
//! rather than hand-written — nothing about implementing `z_put` suggests it.

use std::ffi::{c_char, c_int, c_void, CStr};

use crate::abi::z_loaned_string_t;
use crate::ffi::guard_val;
use crate::result::{ZResult, Z_EINVAL, Z_ENULL, Z_OK};

/// Initialise logging from `RUST_LOG`, falling back to `fallback_filter`
/// (zenoh-c `zc_init_log_from_env_or`): the records the filter admits are printed to the
/// process's standard output, as upstream's printer writes them (`src/lib.rs` of zenoh-c @
/// `pub unsafe extern "C" fn zc_init_log_from_env_or(`). `Z_OK`; `Z_EINVAL` for a fallback that is
/// not UTF-8, as upstream's; `Z_ENULL` for a NULL one.
///
/// The filter is a comma list of directives, each a level (`error` to `trace`, or `off`), a
/// target, or `target=level`: a record's target is one of the few words the library names its
/// records by (`session`, `link`), so a directive naming one of upstream's module paths admits
/// nothing of wz's. On the cooperative engine; the tokio engine, which is leaving, prints nothing.
///
/// # Safety
/// `fallback_filter` must be null or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn zc_init_log_from_env_or(fallback_filter: *const c_char) -> ZResult {
    guard_val(Z_EINVAL, || {
        if fallback_filter.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let Ok(fallback) = unsafe { CStr::from_ptr(fallback_filter) }.to_str() else {
            return Z_EINVAL;
        };
        let filter = std::env::var("RUST_LOG");
        #[cfg(feature = "os-host")]
        handed::to_print(filter.as_deref().unwrap_or(fallback));
        #[cfg(not(feature = "os-host"))]
        let _ = (filter, fallback);
        Z_OK
    })
}

// --- R311y568: the rest of upstream's logging surface -----------------------
//
// Seven symbols the real `libzenohc.so` defines and this cdylib did not. Six of
// them are the `zc_owned_closure_log_t` family — a closure a program installs to
// RECEIVE zenoh's log lines instead of having them printed — and the seventh is
// the env-only initialiser next to the one this module already had.

/// zenoh-c `zc_log_severity_t` (`zenoh_commons.h:290-321`).
///
/// `c_int`, like every other zenoh-c enum this crate mirrors: cbindgen emits a
/// C enum and the C ABI passes it as an `int`.
pub type zc_log_severity_t = c_int;

/// `zc_log_severity_t` — the "trace" level.
pub const ZC_LOG_SEVERITY_TRACE: zc_log_severity_t = 0;
/// `zc_log_severity_t` — the "debug" level.
pub const ZC_LOG_SEVERITY_DEBUG: zc_log_severity_t = 1;
/// `zc_log_severity_t` — the "info" level.
pub const ZC_LOG_SEVERITY_INFO: zc_log_severity_t = 2;
/// `zc_log_severity_t` — the "warn" level.
pub const ZC_LOG_SEVERITY_WARN: zc_log_severity_t = 3;
/// `zc_log_severity_t` — the "error" level.
pub const ZC_LOG_SEVERITY_ERROR: zc_log_severity_t = 4;

/// The C callback a LOG closure carries.
pub type zc_closure_log_callback_t = Option<
    unsafe extern "C" fn(
        severity: zc_log_severity_t,
        msg: *const z_loaned_string_t,
        context: *mut c_void,
    ),
>;

/// Owned log closure (zenoh-c `zc_owned_closure_log_t`) — TRANSPARENT upstream,
/// so it matches field for field like the sample / query / reply closures.
#[repr(C)]
pub struct zc_owned_closure_log_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: zc_closure_log_callback_t,
    pub(crate) drop: crate::abi::z_closure_drop_callback_t,
}

/// Loaned log closure (zenoh-c `zc_loaned_closure_log_t`) — three words, the
/// same footprint as the owned form, which is what makes the loan a cast.
#[repr(C)]
pub struct zc_loaned_closure_log_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: zc_closure_log_callback_t,
    pub(crate) drop: crate::abi::z_closure_drop_callback_t,
}

/// Moved log closure (zenoh-c `zc_moved_closure_log_t`).
#[repr(C)]
pub struct zc_moved_closure_log_t {
    pub(crate) _this: zc_owned_closure_log_t,
}

const _: () = {
    assert!(std::mem::size_of::<zc_owned_closure_log_t>() == 24);
    assert!(std::mem::size_of::<zc_loaned_closure_log_t>() == 24);
    assert!(std::mem::size_of::<zc_moved_closure_log_t>() == 24);
};

impl zc_owned_closure_log_t {
    /// The gravestone value.
    pub(crate) fn null_value() -> Self {
        Self {
            context: std::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

/// Construct a log closure from its parts (zenoh-c `zc_closure_log`).
///
/// # Safety
/// `this_` must be null or valid and writable; `call` / `drop` must be null or
/// valid C function pointers.
#[no_mangle]
pub unsafe extern "C" fn zc_closure_log(
    this_: *mut zc_owned_closure_log_t,
    call: zc_closure_log_callback_t,
    drop: crate::abi::z_closure_drop_callback_t,
    context: *mut c_void,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = zc_owned_closure_log_t {
                context,
                call,
                drop,
            }
        };
    });
}

/// Invoke a log closure (zenoh-c `zc_closure_log_call`).
///
/// Calling an uninitialised closure is a NO-OP, which is upstream's documented
/// behaviour for every closure family.
///
/// # Safety
/// `closure` must be null or a valid loaned log closure; `msg` must be null or a
/// valid loaned string.
#[no_mangle]
pub unsafe extern "C" fn zc_closure_log_call(
    closure: *const zc_loaned_closure_log_t,
    severity: zc_log_severity_t,
    msg: *const z_loaned_string_t,
) {
    guard_val((), || {
        if closure.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let (call, context) = unsafe { ((*closure).call, (*closure).context) };
        let Some(call) = call else {
            return;
        };
        // SAFETY: the caller's function pointer. An unwind back across
        // `extern "C"` is UB, so it is caught here as everywhere else.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            call(severity, msg, context);
        }));
    });
}

/// Borrow a log closure (zenoh-c `zc_closure_log_loan`).
///
/// A pointer CAST — the owned and loaned forms are one layout, which is why they
/// are declared with the same three fields above.
///
/// # Safety
/// `closure` must be null or a valid owned log closure.
#[no_mangle]
pub unsafe extern "C" fn zc_closure_log_loan(
    closure: *const zc_owned_closure_log_t,
) -> *const zc_loaned_closure_log_t {
    closure as *const zc_loaned_closure_log_t
}

/// Drop a log closure, running its `drop(context)` (zenoh-c
/// `zc_closure_log_drop`).
///
/// # Safety
/// `closure_` must be null or a valid moved log closure.
#[no_mangle]
pub unsafe extern "C" fn zc_closure_log_drop(closure_: *mut zc_moved_closure_log_t) {
    guard_val((), || {
        if closure_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let owned = unsafe { &mut (*closure_)._this };
        if let Some(dropfn) = owned.drop {
            let ctx = owned.context;
            // SAFETY: upstream's contract — drop runs once; unwinds are caught.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                dropfn(ctx);
            }));
        }
        *owned = zc_owned_closure_log_t::null_value();
    });
}

/// `true` iff the owned log closure holds a callback (zenoh-c
/// `zc_internal_closure_log_check`).
///
/// # Safety
/// `this_` must be null or a valid owned log closure.
#[no_mangle]
pub unsafe extern "C" fn zc_internal_closure_log_check(
    this_: *const zc_owned_closure_log_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && unsafe { (*this_).call }.is_some()
    })
}

/// Zero an owned log closure (zenoh-c `zc_internal_closure_log_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned log closure.
#[no_mangle]
pub unsafe extern "C" fn zc_internal_closure_log_null(this_: *mut zc_owned_closure_log_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = zc_owned_closure_log_t::null_value() };
    }
}

/// Install a log callback (zenoh-c `zc_init_log_with_callback`): each record at
/// `min_severity` or more serious is handed to `callback` with its severity and its message, as
/// upstream's subscriber hands its events (`src/lib.rs` of zenoh-c @
/// `pub extern "C" fn zc_init_log_with_callback(`).
///
/// On the cooperative engine the records are the session core's diagnostics, handed on where an
/// engine's thread holds nothing of the library (`handed`). The process has one log: a second
/// install, or one beside a logger the host program installed, keeps the first and drops
/// `callback`, as upstream's second global subscriber is refused. The tokio engine, which is
/// leaving, keeps none and drops the closure. Either way the closure is CONSUMED, as upstream's
/// `zc_moved_*` parameter says.
///
/// # Safety
/// `callback` must be null or a valid moved log closure, which is consumed.
#[no_mangle]
pub unsafe extern "C" fn zc_init_log_with_callback(
    min_severity: zc_log_severity_t,
    callback: *mut zc_moved_closure_log_t,
) {
    #[cfg(feature = "os-host")]
    guard_val((), || {
        if callback.is_null() {
            return;
        }
        // SAFETY: the caller's contract; the slot is left a gravestone, the closure the library's.
        let owned = unsafe {
            std::mem::replace(&mut (*callback)._this, zc_owned_closure_log_t::null_value())
        };
        if let Err(refused) = handed::to_closure(min_severity, owned) {
            let mut moved = zc_moved_closure_log_t { _this: refused };
            // SAFETY: a moved closure of this frame's, dropped once.
            unsafe { zc_closure_log_drop(&mut moved) };
        }
    });
    #[cfg(not(feature = "os-host"))]
    {
        let _ = min_severity;
        // SAFETY: the caller's contract, delegated — the drop runs the caller's
        // `drop(context)` and gravestones their slot.
        unsafe { zc_closure_log_drop(callback) };
    }
}

/// Initialise logging from `RUST_LOG` ONLY (zenoh-c `zc_try_init_log_from_env`): with the
/// variable set, the records its filter admits are printed as [`zc_init_log_from_env_or`] prints
/// them; unset, nothing is installed, as upstream's does nothing then.
#[no_mangle]
pub extern "C" fn zc_try_init_log_from_env() {
    guard_val((), || {
        let filter = std::env::var("RUST_LOG");
        #[cfg(feature = "os-host")]
        if let Ok(filter) = filter {
            handed::to_print(&filter);
        }
        #[cfg(not(feature = "os-host"))]
        let _ = filter;
    })
}

/// Stop zenoh's internal runtime (zenoh-c `zc_stop_z_runtime`).
///
/// Stops the process-wide pool of tokio runtimes the sessions' links run on
/// (`wz_runtime_tokio::runtime_pool::WzRuntime::stop_all`): their threads end and what they
/// held is freed, which is what upstream's `ZRuntimePoolGuard` does and why upstream's own leak
/// programs (`z_leak_pub_sub_test`, `z_leak_queryable_get_test`) call it last and then hold a
/// memory checker to zero errors. This was a no-op once, on the belief that wz has no such
/// singleton; it has one, and `valgrind` reported its threads as lost blocks.
///
/// As upstream states it: every structure is to be dropped or undeclared PRIOR to this call, and
/// none of the library can be used after it.
///
/// It lives in this module because it is the other process-lifecycle entry
/// point a `zc_*` program calls, next to log init.
///
/// The cooperative engine has no such pool: a session's read task is its own and ends with the
/// session's close, which upstream's contract has the program make before this call, so there is
/// nothing left to stop.
#[no_mangle]
pub extern "C" fn zc_stop_z_runtime() {
    #[cfg(feature = "engine-tokio")]
    guard_val((), wz_runtime_tokio::runtime_pool::WzRuntime::stop_all);
}

/// The cooperative engine's log as zenoh-c hands its own on: the session core's diagnostics
/// (`wz_session_core::diag`), the one sink of the process, which keeps each record where it is
/// written, on a thread that may hold an engine's locks, and hands it to the program's closure, or
/// prints it, where the delivering thread holds nothing of the library (`diag::flush`, which the
/// engine calls at the end of its passes and the open and the close at their return).
#[cfg(feature = "os-host")]
mod handed {
    use std::collections::VecDeque;
    use std::fmt::{self, Write as _};
    use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

    use wz_runtime_posix::console::{Line, Stream};
    use wz_session_core::diag::{self, Level, Logger, Sink};

    use super::{
        zc_log_severity_t, zc_owned_closure_log_t, ZC_LOG_SEVERITY_DEBUG, ZC_LOG_SEVERITY_ERROR,
        ZC_LOG_SEVERITY_INFO, ZC_LOG_SEVERITY_TRACE, ZC_LOG_SEVERITY_WARN,
    };
    use crate::string::view_string_over;

    /// The most records kept between two deliveries: a record past them is dropped, and the next
    /// delivery first says how many were.
    pub(super) const HELD_RECORDS: usize = 1024;

    /// The bytes of a printed line written at once: a line that fits is one write to standard
    /// output, and a longer one is written whole in pieces of it.
    const PRINTED_LINE: usize = 256;

    /// Where the delivered records go.
    enum Out {
        /// The program's closure.
        Closure(Mutex<Closure>),
        /// The process's standard output, under the filter of a `RUST_LOG`-shaped text.
        Print(Filter),
    }

    /// The program's log closure.
    struct Closure(zc_owned_closure_log_t);

    // SAFETY: zenoh-c calls a log closure from whichever thread logs, so making its context safe to
    // call from any thread is the program's part of the contract.
    unsafe impl Send for Closure {}

    /// One record kept: its severity, its target and its message.
    struct Record {
        severity: zc_log_severity_t,
        target: String,
        message: String,
    }

    /// The records kept since the last delivery, and how many were dropped past [`HELD_RECORDS`].
    struct Held {
        records: VecDeque<Record>,
        dropped: u64,
    }

    static OUT: OnceLock<Out> = OnceLock::new();
    static HELD: Mutex<Held> = Mutex::new(Held {
        records: VecDeque::new(),
        dropped: 0,
    });
    /// One delivery at a time: a flush that finds one under way leaves its records to the next, so
    /// a record the closure's own call writes waits instead of re-entering it.
    static DELIVERING: Mutex<()> = Mutex::new(());
    static LOGGER: Logger<Handed> = Logger::new(Handed);

    fn held() -> MutexGuard<'static, Held> {
        HELD.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The sink the process's logger writes to.
    struct Handed;

    impl Sink for Handed {
        fn write(&self, level: Level, target: &str, args: fmt::Arguments<'_>) {
            if let Some(Out::Print(filter)) = OUT.get() {
                if !filter.admits(target, level) {
                    return;
                }
            }
            let mut message = String::new();
            let _ = message.write_fmt(args);
            let mut held = held();
            if held.records.len() >= HELD_RECORDS {
                held.dropped = held.dropped.saturating_add(1);
                return;
            }
            held.records.push_back(Record {
                severity: severity_of(level),
                target: target.to_owned(),
                message,
            });
        }

        fn flush(&self) {
            let Some(out) = OUT.get() else {
                return;
            };
            let Ok(_delivering) = DELIVERING.try_lock() else {
                return;
            };
            let (records, dropped) = {
                let mut held = held();
                (
                    std::mem::take(&mut held.records),
                    std::mem::take(&mut held.dropped),
                )
            };
            let dropped = (dropped > 0).then(|| Record {
                severity: ZC_LOG_SEVERITY_WARN,
                target: diag::SESSION_TARGET.to_owned(),
                message: format!("{dropped} log record(s) dropped: more than {HELD_RECORDS} held"),
            });
            for record in dropped.iter().chain(records.iter()) {
                deliver(out, record);
            }
        }
    }

    /// Hand `record` to `out`.
    fn deliver(out: &Out, record: &Record) {
        match out {
            Out::Closure(closure) => {
                let closure = closure.lock().unwrap_or_else(PoisonError::into_inner);
                let view = view_string_over(&record.message);
                // SAFETY: the closure is the program's, alive while the library holds it; the
                // view borrows `record`, which outlives the call.
                unsafe {
                    super::zc_closure_log_call(
                        super::zc_closure_log_loan(&closure.0),
                        record.severity,
                        &view,
                    );
                }
            }
            Out::Print(_) => {
                let mut line = Line::<_, PRINTED_LINE>::new(Stream::Out);
                let _ = printed(&mut line, record.severity, &record.target, &record.message);
                line.end();
            }
        }
    }

    /// Write the line a printed record is to `out`: its level, its target and its message.
    pub(super) fn printed(
        out: &mut impl fmt::Write,
        severity: zc_log_severity_t,
        target: &str,
        message: &str,
    ) -> fmt::Result {
        let level = match severity {
            ZC_LOG_SEVERITY_ERROR => "ERROR",
            ZC_LOG_SEVERITY_WARN => "WARN",
            ZC_LOG_SEVERITY_INFO => "INFO",
            ZC_LOG_SEVERITY_DEBUG => "DEBUG",
            _ => "TRACE",
        };
        write!(out, "{level:>5} {target}: {message}")
    }

    /// The zenoh-c severity of a record of `level`.
    pub(super) fn severity_of(level: Level) -> zc_log_severity_t {
        match level {
            Level::Error => ZC_LOG_SEVERITY_ERROR,
            Level::Warn => ZC_LOG_SEVERITY_WARN,
            Level::Info => ZC_LOG_SEVERITY_INFO,
            Level::Debug => ZC_LOG_SEVERITY_DEBUG,
            Level::Trace => ZC_LOG_SEVERITY_TRACE,
        }
    }

    /// The least serious level a record of `min_severity` or more is at, `None` past the most
    /// serious, which admits none.
    pub(super) fn level_of(min_severity: zc_log_severity_t) -> Option<Level> {
        match min_severity {
            ..=ZC_LOG_SEVERITY_TRACE => Some(Level::Trace),
            ZC_LOG_SEVERITY_DEBUG => Some(Level::Debug),
            ZC_LOG_SEVERITY_INFO => Some(Level::Info),
            ZC_LOG_SEVERITY_WARN => Some(Level::Warn),
            ZC_LOG_SEVERITY_ERROR => Some(Level::Error),
            _ => None,
        }
    }

    /// A `RUST_LOG`-shaped filter: the level of every target, and the levels of named ones.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Filter {
        all: Option<Level>,
        targets: Vec<(String, Option<Level>)>,
    }

    impl Filter {
        /// The filter `text` states: each comma-separated directive a level, a target (every
        /// level of it), or `target=level`; an unknown level word reads as a target, as
        /// upstream's filter reads it, and a later directive of the same scope wins.
        pub(super) fn parse(text: &str) -> Self {
            let mut filter = Self {
                all: None,
                targets: Vec::new(),
            };
            for directive in text.split(',').map(str::trim).filter(|d| !d.is_empty()) {
                match directive.split_once('=') {
                    Some((target, level)) => {
                        let level = word_level(level.trim()).unwrap_or(Some(Level::Trace));
                        filter.set(target.trim(), level);
                    }
                    None => match word_level(directive) {
                        Some(level) => filter.all = level,
                        None => filter.set(directive, Some(Level::Trace)),
                    },
                }
            }
            filter
        }

        fn set(&mut self, target: &str, level: Option<Level>) {
            self.targets.retain(|(named, _)| named != target);
            self.targets.push((target.to_owned(), level));
        }

        /// Whether a record of `target` at `level` is printed: by the longest named target it
        /// begins with, else by the level of every target.
        pub(super) fn admits(&self, target: &str, level: Level) -> bool {
            let bound = self
                .targets
                .iter()
                .filter(|(named, _)| target.starts_with(named.as_str()))
                .max_by_key(|(named, _)| named.len())
                .map_or(self.all, |(_, level)| *level);
            bound.is_some_and(|bound| level <= bound)
        }

        /// The least serious level any directive admits, which the facade is bounded by.
        pub(super) fn most_verbose(&self) -> Option<Level> {
            self.targets
                .iter()
                .map(|(_, level)| *level)
                .chain([self.all])
                .max()
                .flatten()
        }
    }

    /// The level a word names in any case, `Some(None)` for `off`, `None` for a word that is no
    /// level.
    fn word_level(word: &str) -> Option<Option<Level>> {
        const WORDS: [(&str, Option<Level>); 6] = [
            ("off", None),
            ("error", Some(Level::Error)),
            ("warn", Some(Level::Warn)),
            ("info", Some(Level::Info)),
            ("debug", Some(Level::Debug)),
            ("trace", Some(Level::Trace)),
        ];
        WORDS
            .iter()
            .find(|(name, _)| word.eq_ignore_ascii_case(name))
            .map(|(_, level)| *level)
    }

    /// Install the process's log as `out`, bounded at `level`: `out` handed back where the
    /// process has a logger already.
    fn install(out: Out, level: Option<Level>) -> Result<(), Out> {
        if diag::install(&LOGGER).is_err() {
            return Err(out);
        }
        OUT.set(out)?;
        diag::set_level(level);
        Ok(())
    }

    /// Hand the records at `min_severity` or more serious to `closure`: `closure` handed back
    /// where the process has a log already.
    pub(super) fn to_closure(
        min_severity: zc_log_severity_t,
        closure: zc_owned_closure_log_t,
    ) -> Result<(), zc_owned_closure_log_t> {
        install(
            Out::Closure(Mutex::new(Closure(closure))),
            level_of(min_severity),
        )
        .map_err(|out| match out {
            Out::Closure(closure) => {
                closure
                    .into_inner()
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            Out::Print(_) => unreachable!("a closure was installed"),
        })
    }

    /// Print the records `filter` admits, where the process has no log yet.
    pub(super) fn to_print(filter: &str) {
        let filter = Filter::parse(filter);
        let level = filter.most_verbose();
        let _ = install(Out::Print(filter), level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    // R311y617 -- ONE COUNTER PAIR PER TEST, and that is the fix for a hosted
    // flake rather than a tidiness preference.
    //
    // Both tests below used to share a single `CALLS` / `DROPS` pair and each
    // opened by resetting it to zero. cargo runs tests in the same binary
    // CONCURRENTLY, so the other test's `store(0)` could land between this
    // one's drop and its assertion: the drop had run, the counter read 0, and
    // the assertion failed on a product that was correct. It reds on the hosted
    // runner and passed five consecutive local runs -- a rate difference, not a
    // behaviour difference, which is exactly the shape that gets mistaken for
    // an environment problem.
    //
    // A serialising mutex would also have hidden it. It is not used, because
    // the coupling is the defect: a C callback cannot capture, so per-test
    // state means per-test statics, and then no ordering between tests exists
    // to get wrong.
    static CLOSURE_CALLS: AtomicU32 = AtomicU32::new(0);
    static CLOSURE_DROPS: AtomicU32 = AtomicU32::new(0);
    #[cfg(not(feature = "os-host"))]
    static INSTALL_DROPS: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn on_log(
        _severity: zc_log_severity_t,
        _msg: *const z_loaned_string_t,
        _context: *mut c_void,
    ) {
        CLOSURE_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    unsafe extern "C" fn on_drop(_context: *mut c_void) {
        CLOSURE_DROPS.fetch_add(1, Ordering::SeqCst);
    }

    #[cfg(not(feature = "os-host"))]
    /// The install test's own drop counter — see the note on the statics.
    unsafe extern "C" fn on_install_drop(_context: *mut c_void) {
        INSTALL_DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// The closure round trip: construct, check, loan, call, drop.
    #[test]
    fn a_log_closure_calls_then_drops_exactly_once() {
        // No reset: these counters belong to this test alone, so their
        // starting value is zero and nothing else can move them.
        let mut closure = zc_owned_closure_log_t::null_value();
        // SAFETY: `closure` is a live stack slot.
        unsafe {
            assert!(
                !zc_internal_closure_log_check(&closure),
                "the gravestone reads as absent"
            );
            zc_closure_log(
                &mut closure,
                Some(on_log),
                Some(on_drop),
                std::ptr::null_mut(),
            );
            assert!(zc_internal_closure_log_check(&closure));
            zc_closure_log_call(
                zc_closure_log_loan(&closure),
                ZC_LOG_SEVERITY_WARN,
                std::ptr::null(),
            );
            assert_eq!(CLOSURE_CALLS.load(Ordering::SeqCst), 1);

            let mut moved = zc_moved_closure_log_t { _this: closure };
            zc_closure_log_drop(&mut moved);
            assert_eq!(CLOSURE_DROPS.load(Ordering::SeqCst), 1);
            // Gravestoned, so a defensive second drop does NOT run the C drop
            // again — the double-free shape.
            zc_closure_log_drop(&mut moved);
            assert_eq!(CLOSURE_DROPS.load(Ordering::SeqCst), 1);
        }
    }

    /// `zc_init_log_with_callback` CONSUMES the closure, and the tokio engine, which keeps no log,
    /// drops it.
    ///
    /// The assertion is on the caller's `drop` having run, not on the call
    /// returning: a version that read the pointer and returned would pass a
    /// weaker test while leaking the caller's context.
    #[cfg(not(feature = "os-host"))]
    #[test]
    fn installing_a_callback_consumes_it() {
        let mut closure = zc_owned_closure_log_t::null_value();
        // SAFETY: as above.
        unsafe {
            zc_closure_log(
                &mut closure,
                Some(on_log),
                Some(on_install_drop),
                std::ptr::null_mut(),
            );
            let mut moved = zc_moved_closure_log_t { _this: closure };
            zc_init_log_with_callback(ZC_LOG_SEVERITY_INFO, &mut moved);
            assert_eq!(
                INSTALL_DROPS.load(Ordering::SeqCst),
                1,
                "the moved closure was not consumed, so its context leaks"
            );
            assert!(!zc_internal_closure_log_check(&moved._this));
        }
    }

    /// Every entry point survives a null argument.
    #[test]
    fn the_null_arguments_are_all_no_ops() {
        // SAFETY: nulls are explicitly in each function's contract.
        unsafe {
            zc_closure_log(std::ptr::null_mut(), None, None, std::ptr::null_mut());
            zc_closure_log_call(std::ptr::null(), ZC_LOG_SEVERITY_ERROR, std::ptr::null());
            assert!(zc_closure_log_loan(std::ptr::null()).is_null());
            zc_closure_log_drop(std::ptr::null_mut());
            assert!(!zc_internal_closure_log_check(std::ptr::null()));
            zc_internal_closure_log_null(std::ptr::null_mut());
        }
        // With `RUST_LOG` set it would install the process's one log, which the cooperative
        // engine's own test of the installed callback holds.
        if std::env::var_os("RUST_LOG").is_none() {
            zc_try_init_log_from_env();
        }
        // `zc_stop_z_runtime` is not called here: it ends the process-wide runtimes, which the
        // other tests of this binary share. It has a process of its own in `tests/`.
    }

    #[cfg(feature = "os-host")]
    static HANDED: std::sync::Mutex<Vec<(zc_log_severity_t, String)>> =
        std::sync::Mutex::new(Vec::new());
    #[cfg(feature = "os-host")]
    static HANDED_DROPS: AtomicU32 = AtomicU32::new(0);
    #[cfg(feature = "os-host")]
    static REFUSED_DROPS: AtomicU32 = AtomicU32::new(0);

    #[cfg(feature = "os-host")]
    unsafe extern "C" fn on_handed(
        severity: zc_log_severity_t,
        msg: *const z_loaned_string_t,
        _context: *mut c_void,
    ) {
        // SAFETY: the library's view, valid for the call.
        let bytes = unsafe { crate::string::loaned_string_bytes(msg) }.unwrap_or_default();
        HANDED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((severity, String::from_utf8_lossy(bytes).into_owned()));
    }

    #[cfg(feature = "os-host")]
    unsafe extern "C" fn on_handed_drop(_context: *mut c_void) {
        HANDED_DROPS.fetch_add(1, Ordering::SeqCst);
    }

    #[cfg(feature = "os-host")]
    unsafe extern "C" fn on_refused_drop(_context: *mut c_void) {
        REFUSED_DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// Whether `message` was handed at `severity`, flushing until it is or a while passed: a
    /// flush another thread's delivery holds leaves its records to the next.
    #[cfg(feature = "os-host")]
    fn handed(severity: zc_log_severity_t, message: &str) -> bool {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            wz_session_core::diag::flush();
            let found = HANDED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .any(|(at, text)| *at == severity && text == message);
            if found || std::time::Instant::now() >= until {
                return found;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// On the cooperative engine the installed callback is kept, not dropped, and is handed each
    /// record at its severity or more serious, with that severity and the record's message, once
    /// a flush runs; a second install is refused and its closure dropped, the first kept. Turned
    /// red by a callback dropped at its install, a record below the severity handed, a severity
    /// mapped off by one, or a second install that replaces the first.
    #[cfg(feature = "os-host")]
    #[test]
    fn an_installed_callback_is_handed_the_records_at_its_severity() {
        let mut closure = zc_owned_closure_log_t::null_value();
        let mut second = zc_owned_closure_log_t::null_value();
        // SAFETY: live stack slots, each moved into the library once.
        unsafe {
            zc_closure_log(
                &mut closure,
                Some(on_handed),
                Some(on_handed_drop),
                std::ptr::null_mut(),
            );
            let mut moved = zc_moved_closure_log_t { _this: closure };
            zc_init_log_with_callback(ZC_LOG_SEVERITY_WARN, &mut moved);
            assert!(
                !zc_internal_closure_log_check(&moved._this),
                "the slot is consumed"
            );
        }
        assert_eq!(
            HANDED_DROPS.load(Ordering::SeqCst),
            0,
            "the installed callback is the library's, not dropped"
        );

        wz_session_core::diag_warn!("a warning the program is handed");
        wz_session_core::diag_info!("a note below the severity");
        assert!(handed(
            ZC_LOG_SEVERITY_WARN,
            "a warning the program is handed"
        ));
        assert!(!HANDED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|(_, text)| text == "a note below the severity"));

        // SAFETY: as above.
        unsafe {
            zc_closure_log(
                &mut second,
                Some(on_handed),
                Some(on_refused_drop),
                std::ptr::null_mut(),
            );
            let mut moved = zc_moved_closure_log_t { _this: second };
            zc_init_log_with_callback(ZC_LOG_SEVERITY_TRACE, &mut moved);
        }
        assert_eq!(
            REFUSED_DROPS.load(Ordering::SeqCst),
            1,
            "a second install is refused"
        );
        wz_session_core::diag_error!("an error after the refused install");
        assert!(handed(
            ZC_LOG_SEVERITY_ERROR,
            "an error after the refused install"
        ));
        assert_eq!(HANDED_DROPS.load(Ordering::SeqCst), 0, "the first is kept");
    }

    /// The severities and the levels map one to one, and a severity past the most serious admits
    /// nothing. Turned red by an off-by-one in either table.
    #[cfg(feature = "os-host")]
    #[test]
    fn a_severity_and_a_level_name_the_same_records() {
        use wz_session_core::diag::Level;
        for (severity, level) in [
            (ZC_LOG_SEVERITY_TRACE, Level::Trace),
            (ZC_LOG_SEVERITY_DEBUG, Level::Debug),
            (ZC_LOG_SEVERITY_INFO, Level::Info),
            (ZC_LOG_SEVERITY_WARN, Level::Warn),
            (ZC_LOG_SEVERITY_ERROR, Level::Error),
        ] {
            assert_eq!(handed::severity_of(level), severity);
            assert_eq!(handed::level_of(severity), Some(level));
        }
        assert_eq!(handed::level_of(ZC_LOG_SEVERITY_ERROR + 1), None);
        assert_eq!(handed::level_of(-1), Some(Level::Trace));
        let mut line = String::new();
        handed::printed(&mut line, ZC_LOG_SEVERITY_WARN, "link", "gone").unwrap();
        assert_eq!(line, " WARN link: gone");
    }

    /// A `RUST_LOG`-shaped filter admits a record by the longest target it names, else by its
    /// level of every target; `off` and an empty filter admit none, and a word that is no level
    /// names a target. Turned red by a target directive that does not override the level of
    /// every target, or a directive's level read the wrong way round.
    #[cfg(feature = "os-host")]
    #[test]
    fn a_filter_admits_by_its_most_specific_directive() {
        use wz_session_core::diag::Level;
        let filter = handed::Filter::parse("warn,link=debug");
        assert!(filter.admits("session", Level::Warn));
        assert!(!filter.admits("session", Level::Info));
        assert!(filter.admits("link", Level::Debug));
        assert!(!filter.admits("link", Level::Trace));
        assert_eq!(filter.most_verbose(), Some(Level::Debug));

        let off = handed::Filter::parse("off");
        assert!(!off.admits("session", Level::Error));
        assert_eq!(off.most_verbose(), None);
        assert_eq!(handed::Filter::parse(""), handed::Filter::parse(" , "));
        assert!(!handed::Filter::parse("").admits("session", Level::Error));

        let named = handed::Filter::parse("error,link");
        assert!(named.admits("link", Level::Trace));
        assert!(!named.admits("session", Level::Warn));
        let later = handed::Filter::parse("link=trace,link=off");
        assert!(!later.admits("link", Level::Error));

        // A level word is read in any case, as upstream's filter reads it.
        let upper = handed::Filter::parse("WARN,link=Debug");
        assert!(upper.admits("session", Level::Warn));
        assert!(!upper.admits("session", Level::Info));
        assert!(upper.admits("link", Level::Debug));
        assert!(!upper.admits("link", Level::Trace));
    }
}
