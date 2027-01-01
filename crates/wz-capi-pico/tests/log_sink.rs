// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The library's own log handed to a sink the program sets, through the C doors
//! (`zext_log_set_callback`, `zext_log_set_level`).
//!
//! The sink, the level and the logger are the process's, so the tests run in a process of their
//! own and one at a time (`alone`), each setting its own sink and leaving none set.

#![cfg(feature = "log-sink")]

use wz_test_panics as _;

// The files a session reads its TLS material from, and the ones a config's document is read from.
#[cfg(any(
    feature = "tls-mbedtls",
    all(feature = "config-document", feature = "call-cause")
))]
#[path = "system/links/scratch.rs"]
mod scratch;
// The program's sessions, on its own time and over its own streams.
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "support/program_streams.rs"]
mod streams;
#[cfg(all(
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "support/program_world.rs"]
mod world;

use std::cell::Cell;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

use wz_capi_pico::log_sink::{
    zext_log_record_t, zext_log_set_callback, zext_log_set_level, zext_log_sink_t,
    ZEXT_LOG_LEVEL_DEBUG, ZEXT_LOG_LEVEL_ERROR, ZEXT_LOG_LEVEL_INFO, ZEXT_LOG_LEVEL_OFF,
    ZEXT_LOG_LEVEL_WARN,
};
use wz_capi_pico::result::{ZResult, ZEXT_ERR_LOG_REENTERED, Z_OK};
use wz_session_core::caps::LOG_MESSAGE_BYTES;

/// The target the tests write their own records to.
const TARGET: &str = "sink-test";

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The process's sink held by one test at a time.
fn alone() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A record as the sink copied it out in its call, with the thread it was called on.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    level: u8,
    module: String,
    message: String,
    dropped: u32,
    truncated: bool,
    thread: ThreadId,
}

/// What a test's sink was handed, how often its `drop` ran, and what the doors answered when it
/// called them from inside its `write`.
#[derive(Default)]
struct Kept {
    records: Mutex<Vec<Seen>>,
    drops: AtomicUsize,
    call_doors: AtomicBool,
    answered: Mutex<Vec<(ZResult, ZResult)>>,
}

impl Kept {
    /// A sink the process keeps for as long as it runs: a sink is the library's until its `drop`.
    fn leaked() -> &'static Self {
        Box::leak(Box::default())
    }

    /// The sink's table over this `Kept`.
    fn sink(&'static self) -> zext_log_sink_t {
        zext_log_sink_t {
            struct_size: std::mem::size_of::<zext_log_sink_t>(),
            context: std::ptr::from_ref(self).cast_mut().cast(),
            write: Some(keep),
            drop: Some(let_go),
        }
    }

    /// The records of `module` handed to the sink so far.
    fn of(&self, module: &str) -> Vec<Seen> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|seen| seen.module == module)
            .cloned()
            .collect()
    }

    /// The messages of `module` handed to the sink so far, with their levels.
    fn messages(&self, module: &str) -> Vec<(u8, String)> {
        self.of(module)
            .into_iter()
            .map(|seen| (seen.level, seen.message))
            .collect()
    }
}

/// The sink's `write`: copy the record out, and call the doors when the test asks.
unsafe extern "C" fn keep(context: *mut c_void, record: *const zext_log_record_t) {
    // SAFETY: the context is a leaked `Kept`, the record the library's for the call, its texts
    // NUL-terminated.
    let (kept, record) = unsafe { (&*(context as *const Kept), &*record) };
    let text = |at: *const std::ffi::c_char| {
        // SAFETY: as above.
        unsafe { CStr::from_ptr(at) }.to_string_lossy().into_owned()
    };
    assert_eq!(record.struct_size, std::mem::size_of::<zext_log_record_t>());
    kept.records
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Seen {
            level: record.level,
            module: text(record.module),
            message: text(record.message),
            dropped: record.dropped,
            truncated: record.truncated,
            thread: std::thread::current().id(),
        });
    if kept.call_doors.swap(false, Ordering::SeqCst) {
        // SAFETY: null is no sink; the door refuses it before reading it here.
        let set = unsafe { zext_log_set_callback(std::ptr::null()) };
        let level = zext_log_set_level(ZEXT_LOG_LEVEL_DEBUG);
        kept.answered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((set, level));
    }
}

/// The sink's `drop`: counted.
unsafe extern "C" fn let_go(context: *mut c_void) {
    // SAFETY: the context is a leaked `Kept`.
    unsafe { &*(context as *const Kept) }
        .drops
        .fetch_add(1, Ordering::SeqCst);
}

/// Set `kept`'s sink.
fn set(kept: &'static Kept) {
    let sink = kept.sink();
    // SAFETY: a table of its size, whose calls stay valid for as long as the process runs.
    assert_eq!(unsafe { zext_log_set_callback(&sink) }, Z_OK);
}

/// Set no sink.
fn unset() {
    // SAFETY: null is no sink.
    assert_eq!(unsafe { zext_log_set_callback(std::ptr::null()) }, Z_OK);
}

/// Counts the times it is formatted.
struct Counted<'a>(&'a Cell<u32>);

impl std::fmt::Display for Counted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.set(self.0.get() + 1);
        f.write_str("counted")
    }
}

/// A record at the level reaches the sink with its level, module and message at the next
/// delivery, and one written with no target under "session"; one below the level is not formatted,
/// and is once the level is lowered; with no sink set nothing is formatted, and the sink let go of
/// had its `drop` run once. Turned red by a level read the wrong way round, a record without a
/// target handed on under its module's path, a record formatted for no sink, or a sink dropped
/// twice or never.
#[test]
fn a_record_at_the_level_reaches_the_sink_and_one_below_is_not_formatted() {
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let formatted = Cell::new(0);
    wz_session_core::diag_warn!(target: TARGET, "lost {}", 3);
    wz_session_core::diag_debug!(target: TARGET, "{}", Counted(&formatted));
    wz_session_core::diag::flush();
    assert_eq!(
        formatted.get(),
        0,
        "a record below the level is not formatted"
    );
    assert_eq!(
        kept.messages(TARGET),
        [(ZEXT_LOG_LEVEL_WARN, "lost 3".to_owned())]
    );

    // A record that names no target reaches the sink under "session", never the path of the module
    // that wrote it.
    wz_session_core::diag_warn!("untargeted {}", 7177);
    wz_session_core::diag::flush();
    assert!(
        kept.messages("session")
            .contains(&(ZEXT_LOG_LEVEL_WARN, "untargeted 7177".to_owned())),
        "{:?}",
        kept.records.lock().unwrap_or_else(PoisonError::into_inner)
    );

    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_DEBUG), Z_OK);
    wz_session_core::diag_debug!(target: TARGET, "{}", Counted(&formatted));
    wz_session_core::diag::flush();
    assert_eq!(formatted.get(), 1);
    assert_eq!(
        kept.messages(TARGET).last(),
        Some(&(ZEXT_LOG_LEVEL_DEBUG, "counted".to_owned()))
    );

    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_OFF), Z_OK);
    wz_session_core::diag_error!(target: TARGET, "{}", Counted(&formatted));
    assert_eq!(formatted.get(), 1, "off formats nothing");
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);

    unset();
    assert_eq!(kept.drops.load(Ordering::SeqCst), 1, "dropped once");
    wz_session_core::diag_error!(target: TARGET, "{}", Counted(&formatted));
    wz_session_core::diag::flush();
    assert_eq!(formatted.get(), 1, "with no sink nothing is formatted");
    assert_eq!(kept.of(TARGET).len(), 2, "nor handed to the sink let go of");
}

/// What a library of the additional features built apart hands through the interface reaches the sink as
/// a warning of the library's own, its text as it came; no text and one that is not UTF-8 are refused and
/// nothing is written. Turned red by a text read as a format, or one of a refused call handed on.
#[cfg(feature = "transfer-endpoint")]
#[test]
fn a_warning_handed_through_the_interface_reaches_the_sink() {
    use wz_capi_pico::ext_interface::zext_interface_warn;
    use wz_capi_pico::result::{Z_EINVAL, Z_ERR_NULL};
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let text = "warned of {} and {key}";
    // SAFETY: each text is its bytes for the call, or none.
    let told = unsafe {
        [
            zext_interface_warn(std::ptr::null(), 4),
            zext_interface_warn([0xff_u8; 4].as_ptr().cast(), 4),
            zext_interface_warn(text.as_ptr().cast(), text.len()),
        ]
    };
    assert_eq!(told, [Z_ERR_NULL, Z_EINVAL, Z_OK]);
    wz_session_core::diag::flush();
    assert_eq!(
        kept.messages("session"),
        [(ZEXT_LOG_LEVEL_WARN, text.to_owned())]
    );
    unset();
}

/// A record the state machines' runtime writes under its own name reaches the sink under
/// "machine", the word of what it is about, and no record names the runtime. Turned red by a
/// record handed on under the target it was written with.
#[test]
fn the_state_machines_records_reach_the_sink_under_machine() {
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    wz_session_core::diag_warn!(target: "sce", "a step refused {}", 4);
    wz_session_core::diag::flush();
    assert!(kept.of("sce").is_empty(), "no record names the runtime");
    assert!(
        kept.messages("machine")
            .contains(&(ZEXT_LOG_LEVEL_WARN, "a step refused 4".to_owned())),
        "{:?}",
        kept.records.lock().unwrap_or_else(PoisonError::into_inner)
    );
    unset();
}

/// A sink replaced is dropped once and handed nothing after; the records go to the one that
/// replaced it, and the doors called from inside its `write` are refused, the sink and the level
/// left as they were. Turned red by a replaced sink still written to, a drop run on the wrong
/// sink, or a door that changed the sink from inside a delivery.
#[test]
fn a_sink_replaced_is_dropped_once_and_the_doors_are_refused_inside_write() {
    let _alone = alone();
    let (first, second) = (Kept::leaked(), Kept::leaked());
    set(first);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    set(second);
    assert_eq!(first.drops.load(Ordering::SeqCst), 1);
    assert_eq!(second.drops.load(Ordering::SeqCst), 0);

    second.call_doors.store(true, Ordering::SeqCst);
    wz_session_core::diag_warn!(target: TARGET, "to the second");
    wz_session_core::diag::flush();
    assert_eq!(
        *second
            .answered
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
        [(ZEXT_ERR_LOG_REENTERED, ZEXT_ERR_LOG_REENTERED)]
    );
    wz_session_core::diag_warn!(target: TARGET, "still the second");
    wz_session_core::diag_debug!(target: TARGET, "below the level kept");
    wz_session_core::diag::flush();
    assert!(
        first.of(TARGET).is_empty(),
        "the replaced sink is handed nothing"
    );
    assert_eq!(
        second.messages(TARGET),
        [
            (ZEXT_LOG_LEVEL_WARN, "to the second".to_owned()),
            (ZEXT_LOG_LEVEL_WARN, "still the second".to_owned()),
        ]
    );
    unset();
    assert_eq!(second.drops.load(Ordering::SeqCst), 1);
    assert_eq!(
        first.drops.load(Ordering::SeqCst),
        1,
        "the first is not dropped again"
    );
}

/// A message past the build's bound reaches the sink cut at the bound and marked; one of the
/// bound is whole and unmarked. Turned red by a cut that is not marked, or a record that is not
/// cut.
#[test]
fn a_message_past_the_bound_reaches_the_sink_cut_and_marked() {
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let whole = "x".repeat(LOG_MESSAGE_BYTES);
    wz_session_core::diag_warn!(target: TARGET, "{whole}");
    wz_session_core::diag_error!(target: TARGET, "{whole}tail");
    wz_session_core::diag::flush();
    let seen: Vec<(u8, usize, bool)> = kept
        .of(TARGET)
        .into_iter()
        .map(|seen| (seen.level, seen.message.len(), seen.truncated))
        .collect();
    assert_eq!(
        seen,
        [
            (ZEXT_LOG_LEVEL_WARN, LOG_MESSAGE_BYTES, false),
            (ZEXT_LOG_LEVEL_ERROR, LOG_MESSAGE_BYTES, true),
        ]
    );
    unset();
}

/// A full ring says in the log that it drops its oldest elements, at the first and each time their
/// count doubles, naming the places it was made with, as information, for its program chose so; a full
/// fifo of a library of one thread warns of the newest. A channel with a place for each element says nothing, nor does a full ring whose
/// program closed it, which takes and drops none. Turned red by a drop that says nothing, by one said
/// for every element, by a ring that warns, or by an element refused at the close counted among them
/// (`push` in `src/handlers.rs`).
#[test]
fn a_full_channel_says_at_each_doubling_how_many_it_dropped() {
    use wz_capi_pico::handlers::{
        _z_ring_mt_clear, _z_ring_mt_close, _z_ring_mt_init, _z_ring_mt_push, _z_ring_mt_t,
    };
    unsafe extern "C" fn free(slot: *mut *mut c_void) {
        // SAFETY: an element of `elem`'s, released once.
        unsafe {
            drop(Box::from_raw((*slot).cast::<usize>()));
            *slot = std::ptr::null_mut();
        }
    }
    fn elem() -> *const c_void {
        Box::into_raw(Box::new(1usize)).cast_const().cast()
    }
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_INFO), Z_OK);
    let said = |level: u8, places: usize, dropped: u32| {
        let (kind, which) = if level == ZEXT_LOG_LEVEL_INFO {
            ("ring", "oldest")
        } else {
            ("fifo", "newest")
        };
        let message = format!(
            "a {kind} of {places} is full and drops its {which} element (dropped so far: {dropped}): the \
             program receives slower than they come"
        );
        (level, message)
    };
    let mut expected = Vec::new();
    // SAFETY: collections of this frame, cleared once, and elements each handed to one push.
    unsafe {
        for (places, pushed, tells) in [(2, 7, &[1, 2, 4][..]), (3, 3, &[]), (1, 2, &[1])] {
            let mut ring = std::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), places), Z_OK);
            for _ in 0..pushed {
                assert_eq!(
                    _z_ring_mt_push(elem(), ring.as_mut_ptr().cast(), Some(free)),
                    Z_OK
                );
            }
            expected.extend(tells.iter().map(|&n| said(ZEXT_LOG_LEVEL_INFO, places, n)));
            assert_eq!(_z_ring_mt_close(ring.as_mut_ptr()), Z_OK);
            for _ in 0..4 {
                assert_ne!(
                    _z_ring_mt_push(elem(), ring.as_mut_ptr().cast(), Some(free)),
                    Z_OK,
                    "a closed ring takes none"
                );
            }
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(free));
        }
    }
    #[cfg(not(feature = "multi-thread"))]
    {
        use wz_capi_pico::handlers::{
            _z_fifo_mt_clear, _z_fifo_mt_init, _z_fifo_mt_push, _z_fifo_mt_t,
        };
        // SAFETY: as above.
        unsafe {
            for (places, pushed, tells) in [(3, 6, &[1, 2][..]), (5, 5, &[]), (4, 5, &[1])] {
                let mut fifo = std::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
                assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), places), Z_OK);
                for _ in 0..pushed {
                    assert_eq!(
                        _z_fifo_mt_push(elem(), fifo.as_mut_ptr().cast(), Some(free)),
                        Z_OK
                    );
                }
                _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(free));
                expected.extend(tells.iter().map(|&n| said(ZEXT_LOG_LEVEL_WARN, places, n)));
            }
        }
    }
    wz_session_core::diag::flush();
    assert_eq!(kept.messages("session"), expected);
    unset();
}

/// The names a config's document states and its session does not read are told as the session opens,
/// in one line, of every session opened over it, and not as the document is handed; a protection no
/// session gives is told by its name and refuses the open; and no value of either is told. Turned
/// red by a member stepped over in silence, by a line told of a document alone or of the first
/// session's alone, by a line of each name, or by a line that holds a value.
#[cfg(all(feature = "config-document", feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn an_open_tells_the_sink_what_of_its_config_no_session_reads() {
    use wz_capi_pico::config_policy::zext_config_apply_document;
    use wz_capi_pico::result::ZEXT_ERR_UNSUPPORTED;
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
        z_owned_session_t, zp_config_insert, Z_CONFIG_LISTEN_KEY,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    // A chain no handshake could present: the open refuses it past its reading of the config, with
    // nothing bound.
    let files = scratch::Scratch::new("config-told");
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    let chain = files.file("chain.pem", &format!("{}\n", cert.trim_end()).repeat(64));
    let key = files.file("key.pem", &key);
    let text = |text: &str| std::ffi::CString::new(text).expect("no NUL");
    let told = || {
        wz_session_core::diag::flush();
        let mut told = kept.messages("session");
        told.retain(|(_, message)| message.contains("read:") || message.contains("protect"));
        told
    };
    // How many lines stood as the open began.
    let handed = Cell::new(0);
    // What the open of a config of `document` and `keys` answered: its chain is refused, so none
    // stays open.
    let open = |document: &str, keys: &[(u8, &str)]| {
        // SAFETY: a fresh config, moved into the open, texts live for their calls, and a session
        // the failed open left unopened.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let loaned = z_config_loan_mut(&mut cfg);
            assert_eq!(
                zext_config_apply_document(loaned, text(document).as_ptr()),
                Z_OK,
                "{document}"
            );
            for (key, value) in [
                (Z_CONFIG_LISTEN_KEY, c"tls/127.0.0.1:7447"),
                (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, &chain),
                (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, &key),
            ] {
                assert_eq!(zp_config_insert(loaned, key, value.as_ptr()), Z_OK);
            }
            for (key, value) in keys {
                assert_eq!(zp_config_insert(loaned, *key, text(value).as_ptr()), Z_OK);
            }
            handed.set(told().len());
            let mut session: z_owned_session_t = std::mem::zeroed();
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null())
        }
    };
    assert_ne!(
        open("{ transport: { unicast: null } }", &[]),
        Z_OK,
        "the chain is refused"
    );
    assert_eq!(told(), [], "CONTROL: a document that states nothing unread");

    const UNREAD: &str = "{ adminspace: { enabled: true }, \
                            transport: { unicast: { accept_pending: 4711, bogus: 1 } } }";
    for session in 0..2 {
        assert_ne!(open(UNREAD, &[]), Z_OK, "the chain is refused");
        assert_eq!(handed.get(), session, "the document alone tells nothing");
        let told = told();
        assert_eq!(told.len(), session + 1, "{told:?}");
        assert_eq!(
            told.last(),
            Some(&(
                ZEXT_LOG_LEVEL_WARN,
                "z_open: the config's document states what this session does not read: \
                 transport/unicast, transport/unicast/accept_pending, adminspace/enabled"
                    .to_owned()
            ))
        );
    }

    const ASKS: &str = "{ transport: { auth: { usrpwd: { user: 'alice' } } } }";
    assert_eq!(
        open(ASKS, &[(0x43, "alice"), (0x44, "secret")]),
        ZEXT_ERR_UNSUPPORTED
    );
    let told = told();
    assert_eq!(
        told.get(2..),
        Some(
            &[(
                ZEXT_LOG_LEVEL_WARN,
                "z_open: the config asks for what no session of this library protects by: \
                 transport/auth/usrpwd/user, Z_CONFIG_USER_KEY, Z_CONFIG_PASSWORD_KEY"
                    .to_owned()
            )][..]
        )
    );
    unset();
}

/// The settings an open took and no reader reads are told as it opens, each kind in a line: the keys
/// by their numbers, a mode the listener overrides, a key of an endpoint its link does not read, a
/// policy and a limit of a machine this build has not, and the attributes of a thread; and no value
/// of any. Turned red by any of them stepped over in silence, or by a line that holds a value.
#[cfg(all(feature = "config-document", feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn an_open_tells_the_sink_each_setting_no_reader_reads() {
    use wz_capi_pico::config_policy::zext_config_apply_document;
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_open_options_default,
        z_open_options_t, z_owned_config_t, z_owned_session_t, zp_config_insert,
        Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    // A chain no handshake could present: the open refuses it past what it tells, with nothing
    // bound.
    let files = scratch::Scratch::new("settings-told");
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    let chain = files.file("chain.pem", &format!("{}\n", cert.trim_end()).repeat(64));
    let key = files.file("key.pem", &key);
    // The attributes of no thread: the open reads no more of them than that they are there.
    #[cfg(feature = "multi-thread")]
    let mut attributes = std::mem::MaybeUninit::<wz_capi_pico::sync::z_task_attr_t>::zeroed();
    // SAFETY: a fresh config, moved into the open, texts and options live for their calls, and a
    // session the failed open left unopened.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let loaned = z_config_loan_mut(&mut cfg);
        let document = c"{ zext: { policies: { 'routing-face-drive': 'one-task' }, \
                           limits: { ROUTER_MAX_TOKENS: 4711 } } }";
        assert_eq!(zext_config_apply_document(loaned, document.as_ptr()), Z_OK);
        for (key, value) in [
            (Z_CONFIG_MODE_KEY, c"client"),
            (
                Z_CONFIG_LISTEN_KEY,
                c"tls/127.0.0.1:7447#verify_name_on_connect=4711",
            ),
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, &chain),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, &key),
            (Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY, c"/4711"),
            (0x46, c"udp/224.0.0.224:4711"),
        ] {
            assert_eq!(zp_config_insert(loaned, key, value.as_ptr()), Z_OK);
        }
        // The key of limits, which a build without `config-limits` refuses.
        #[cfg(feature = "config-limits")]
        assert_eq!(
            zp_config_insert(loaned, 0xC0, c"ROUTER_MAX_QUERYABLES=4711".as_ptr()),
            Z_OK
        );
        let mut options: z_open_options_t = std::mem::zeroed();
        z_open_options_default(&mut options);
        #[cfg(feature = "multi-thread")]
        {
            options.executor_task_attributes = attributes.as_mut_ptr();
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        let opened = z_open(&mut session, z_config_move(&mut cfg), &options);
        assert_ne!(opened, Z_OK, "the chain is refused");
    }
    wz_session_core::diag::flush();
    let told = kept.messages("session");
    let mut expected = vec![
        "z_open: the config holds keys this session does not read: 0x54, 0x46",
        "z_open: the config listens, so the session is a peer, whatever Z_CONFIG_MODE_KEY says",
        "the endpoint tls/127.0.0.1:7447: the key `verify_name_on_connect` is passed over, unread",
        "z_open: the config states policies this build has not: routing-face-drive",
        "z_open: the config's document states limits this build has not: ROUTER_MAX_TOKENS",
    ];
    if cfg!(feature = "config-limits") {
        expected.push(
            "z_open: ZEXT_CONFIG_LIMITS_KEY states limits this build has not: ROUTER_MAX_QUERYABLES",
        );
    }
    if cfg!(feature = "multi-thread") {
        expected.push("z_open: the task attributes it is handed are not read");
    }
    let lines: Vec<&str> = told.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines.get(..expected.len()), Some(&expected[..]), "{told:?}");
    assert!(!lines.iter().any(|line| line.contains("4711")), "{told:?}");

    // The two starts of a task, asked of no session, which they refuse once they told.
    #[cfg(feature = "multi-thread")]
    {
        use wz_capi_pico::{zp_start_lease_task, zp_start_read_task, zp_task_read_options_t};
        let options = zp_task_read_options_t {
            task_attributes: attributes.as_mut_ptr(),
        };
        let none = zp_task_read_options_t {
            task_attributes: std::ptr::null_mut(),
        };
        let before = kept.messages("session").len();
        for options in [&none, &options] {
            let options = std::ptr::from_ref(options).cast();
            // SAFETY: no session, and options live for the calls.
            unsafe {
                assert_ne!(zp_start_read_task(std::ptr::null_mut(), options), Z_OK);
                assert_ne!(zp_start_lease_task(std::ptr::null_mut(), options), Z_OK);
            }
        }
        wz_session_core::diag::flush();
        let told = kept.messages("session").split_off(before);
        let lines: Vec<&str> = told.iter().map(|(_, line)| line.as_str()).collect();
        assert_eq!(
            lines,
            [
                "zp_start_read_task: the task attributes it is handed are not read",
                "zp_start_lease_task: the task attributes it is handed are not read",
            ]
        );
    }
    unset();
}

/// Roots a `tls/` listener is given and asks no client for a certificate by are told of, by the key's
/// name where its endpoint states them and by its number where the session does: whoever wrote them
/// may take its peers for checked. Under mutual TLS, and at a dial, they are read and nothing is
/// told. Turned red by roots a listener passes over in silence, or by ones it reads told of.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn a_listener_that_checks_no_client_tells_the_sink_of_its_roots() {
    use wz_capi_pico::{
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
        Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY, Z_CONFIG_TLS_ENABLE_MTLS_KEY,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("roots-told");
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    // A chain no handshake could present: the open refuses it past what it tells, with nothing
    // bound or dialled.
    let chain = files.file("chain.pem", &format!("{}\n", cert.trim_end()).repeat(64));
    let (roots, key) = (files.file("roots.pem", &cert), files.file("key.pem", &key));
    let own = format!(
        "tls/127.0.0.1:7447#root_ca_certificate={}",
        roots.to_str().expect("a path of the test's own")
    );
    let own = std::ffi::CString::new(own).expect("an endpoint holds no NUL");
    let told = |settings: &[(u8, &std::ffi::CStr)]| {
        let before = kept.messages("session").len();
        assert_ne!(open_of(settings), Z_OK, "the chain is refused");
        wz_session_core::diag::flush();
        let lines = kept.messages("session").split_off(before);
        lines
            .into_iter()
            .map(|(_, line)| line)
            .filter(|line| line.contains("read"))
            .collect::<Vec<_>>()
    };
    let bare = c"tls/127.0.0.1:7447";
    let presents = [
        (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, chain.as_c_str()),
        (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, key.as_c_str()),
    ];
    let proves = [
        (Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY, chain.as_c_str()),
        (Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY, key.as_c_str()),
        (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"true"),
    ];
    let by_session = (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, roots.as_c_str());
    let mutual = (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"true");
    let [chain, key] = presents;
    assert_eq!(
        told(&[(Z_CONFIG_LISTEN_KEY, &own), chain, key]),
        ["the endpoint tls/127.0.0.1:7447: the key `root_ca_certificate` is passed over, unread"]
    );
    // A peer that gossips dials the nodes it is told of by the session's roots.
    if !cfg!(feature = "gossip") {
        assert_eq!(
            told(&[(Z_CONFIG_LISTEN_KEY, bare), chain, key, by_session]),
            ["z_open: the config holds keys this session does not read: 0x4B"]
        );
    }
    let none: [String; 0] = [];
    assert_eq!(
        told(&[(Z_CONFIG_LISTEN_KEY, &own), chain, key, mutual]),
        none
    );
    let [chain, key, asks] = proves;
    assert_eq!(
        told(&[(Z_CONFIG_CONNECT_KEY, &own), chain, key, asks]),
        none
    );
    unset();
}

/// A `tls/` listener refused for a key its link does not read tells the sink that key once, and
/// nothing of the roots its mutual TLS lacks. Turned red by the material made before the keys are
/// judged, or by a judgement told twice.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn an_endpoint_refused_for_an_unread_key_tells_the_sink_that_key_once() {
    use wz_capi_pico::result::Z_ERR_CONFIG_LOCATOR_INVALID;
    use wz_capi_pico::Z_CONFIG_LISTEN_KEY;

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let at = c"tls/127.0.0.1:7447#none=lo;enable_mtls=true";
    assert_eq!(
        open_of(&[(Z_CONFIG_LISTEN_KEY, at)]),
        Z_ERR_CONFIG_LOCATOR_INVALID
    );
    wz_session_core::diag::flush();
    let told = kept.messages("session");
    let refused = "the endpoint tls/127.0.0.1:7447 is refused: its link reads no key `none`";
    let named = told.iter().filter(|(_, line)| line == refused).count();
    assert_eq!(named, 1, "{told:?}");
    assert!(
        !told.iter().any(|(_, line)| line.contains("roots")),
        "{told:?}"
    );
    unset();
}

/// A listen on an endpoint whose metadata asks for what its link does not have names each of its keys
/// in the log, no value of them, and goes on to what refuses it here. CONTROL: the same endpoint with
/// no metadata tells of none. Turned red by a metadata passed over with no word
/// (`EndpointView::tell_unread_metadata`), in a build of one thread too.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn a_listeners_metadata_no_link_reads_is_told_of_by_its_keys() {
    use wz_capi_pico::{
        Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    };
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("metadata-told");
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    // A chain no handshake could present: the open refuses it past what it tells, with nothing
    // bound.
    let chain = files.file("chain.pem", &format!("{}\n", cert.trim_end()).repeat(64));
    let key = files.file("key.pem", &key);
    let told = |endpoint: &std::ffi::CStr| {
        let before = kept.messages("session").len();
        let opened = open_of(&[
            (Z_CONFIG_LISTEN_KEY, endpoint),
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, &chain),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, &key),
        ]);
        assert_ne!(opened, Z_OK, "the chain is refused");
        wz_session_core::diag::flush();
        let lines = kept.messages("session").split_off(before);
        lines
            .into_iter()
            .map(|(_, line)| line)
            .filter(|line| line.contains("passed over"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        told(c"tls/127.0.0.1:7447?rel=1;prio=hidden"),
        ["rel", "prio"].map(|key| format!(
            "the endpoint tls/127.0.0.1:7447: the key `{key}` is passed over, unread"
        ))
    );
    assert!(told(c"tls/127.0.0.1:7447").is_empty(), "CONTROL");
    unset();
}

/// A group endpoint that states a key of its sending socket is told of by that key, where the build reads
/// none of the three, with the capability that reads them, once each and no value of them, and the open
/// goes on to what refuses it here. CONTROLs: a key no build reads is named alone, and an endpoint of the
/// keys read names none. Turned red by a send key passed over in zenoh-pico's silence, or named as any
/// other (`wz_session_core::group_locator::tell_unread_keys`).
#[cfg(feature = "multicast-transport")]
#[test]
fn a_groups_key_this_build_reads_not_is_told_of_with_what_reads_it() {
    use wz_capi_pico::{Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY};
    use wz_session_core::group_locator::PairRule;

    // Under zenoh's rule a build that reads none of the three refuses the endpoint by its key.
    if !PairRule::OF_THE_BUILD.is_pico() {
        return;
    }
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let told = |endpoint: &std::ffi::CStr| {
        let before = kept.messages("session").len();
        let opened = open_of(&[
            (Z_CONFIG_MODE_KEY, c"peer"),
            (Z_CONFIG_LISTEN_KEY, endpoint),
        ]);
        assert_ne!(opened, Z_OK, "the host has no such interface");
        wz_session_core::diag::flush();
        let lines = kept.messages("session").split_off(before);
        lines
            .into_iter()
            .map(|(_, line)| line)
            .filter(|line| line.contains("passed over"))
            .collect::<Vec<_>>()
    };
    let at = "the endpoint udp/239.255.0.9:7499";
    let mut right = vec![format!("{at}: the key `other` is passed over, unread")];
    if !cfg!(feature = "multicast-locator-keys") {
        right.extend(["ttl", "bind", "dscp"].map(|key| {
            format!(
                "{at}: the key `{key}` is passed over, unread: a build with \
                 multicast-locator-keys reads it"
            )
        }));
    }
    let stated = c"udp/239.255.0.9:7499#iface=wz-none0;other=1;ttl=2;bind=127.0.0.1:7498;dscp=8";
    assert_eq!(told(stated), right);
    assert!(
        told(c"udp/239.255.0.9:7499#iface=wz-none0").is_empty(),
        "CONTROL"
    );
    unset();
}

/// The answer of an open of `settings`, which it lets go of where it opened.
#[cfg(any(
    all(feature = "peer", feature = "tls-mbedtls"),
    all(feature = "tls-mbedtls", feature = "link-tls-psk"),
    feature = "multicast-transport"
))]
fn open_of(settings: &[(u8, &std::ffi::CStr)]) -> ZResult {
    open_stating(settings, |_| {})
}

/// [`open_of`] of a config `state` states more of, past what the keys hold.
#[cfg(any(
    all(feature = "peer", feature = "tls-mbedtls"),
    all(feature = "tls-mbedtls", feature = "link-tls-psk"),
    feature = "multicast-transport",
    feature = "link-settings",
    feature = "key-wire-forms"
))]
fn open_stating(
    settings: &[(u8, &std::ffi::CStr)],
    state: impl FnOnce(*mut wz_capi_pico::z_loaned_config_t),
) -> ZResult {
    use wz_capi_pico::{
        z_config_loan_mut, z_config_move, z_open, z_owned_session_t, z_session_drop, z_session_move,
    };
    let mut cfg = config_of(settings);
    // SAFETY: a config of this frame, moved into the open, and a session let go of only once opened.
    unsafe {
        state(z_config_loan_mut(&mut cfg));
        let mut session: z_owned_session_t = std::mem::zeroed();
        let opened = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
        if opened == Z_OK {
            z_session_drop(z_session_move(&mut session));
        }
        opened
    }
}

/// A config of `settings` alone beside the defaults.
#[cfg(any(
    all(feature = "peer", feature = "tls-mbedtls"),
    all(feature = "tls-mbedtls", feature = "link-tls-psk"),
    feature = "multicast-transport",
    feature = "link-settings",
    feature = "key-wire-forms",
    feature = "scout",
    feature = "open-table-tool"
))]
fn config_of(settings: &[(u8, &std::ffi::CStr)]) -> wz_capi_pico::z_owned_config_t {
    use wz_capi_pico::{z_config_default, z_config_loan_mut, zp_config_insert};
    // SAFETY: a fresh config of this frame, and texts live for their calls.
    unsafe {
        let mut cfg: wz_capi_pico::z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in settings {
            let loaned = z_config_loan_mut(&mut cfg);
            assert_eq!(zp_config_insert(loaned, *key, value.as_ptr()), Z_OK);
        }
        cfg
    }
}

/// Why a call was refused reaches the sink as that call returns, on its own thread, with no session's
/// thread and no later call to hand it on: the calls that open a session, make or tell an open table,
/// plan a config or scout, each refused before a session is made. Turned red by a call that returns
/// past the handing on.
#[cfg(feature = "open-table")]
#[test]
fn a_refused_call_hands_on_why_as_it_returns() {
    use std::ptr::null;
    use wz_capi_pico::open_table::door::{zext_open_from, zext_open_table_t};
    use wz_capi_pico::z_owned_session_t;

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let told_by = |name: &str, call: &dyn Fn() -> ZResult| {
        let handed = || {
            let records = kept.records.lock().unwrap_or_else(PoisonError::into_inner);
            records.iter().map(|seen| seen.thread).collect::<Vec<_>>()
        };
        let before = handed().len();
        assert_ne!(call(), Z_OK, "{name} is refused");
        let threads = handed().split_off(before);
        assert!(!threads.is_empty(), "{name} handed on why");
        assert!(
            threads.iter().all(|at| *at == std::thread::current().id()),
            "{name} handed it on where it was called"
        );
    };

    // A head alone, of a layout past every one.
    let later = zext_open_table_t {
        struct_size: std::mem::size_of::<zext_open_table_t>(),
        reserved_size: Default::default(),
        table_format: u32::MAX,
        table_size: std::mem::size_of::<zext_open_table_t>() as u32,
        digest: [0; 32],
        flags: 0,
        reserved: [0; 4],
    };
    let len = std::mem::size_of_val(&later);
    told_by("zext_open_from", &|| {
        // SAFETY: a table of its length, and an unopened session of this frame.
        unsafe {
            let mut session: z_owned_session_t = std::mem::zeroed();
            zext_open_from(&mut session, &later, len, null(), null(), null())
        }
    });
    #[cfg(feature = "open-table-tool")]
    {
        use wz_capi_pico::open_table::door::{
            zext_open_table_from_config, zext_open_table_to_text,
        };
        // Z_CONFIG_PASSWORD_KEY.
        const PASSWORD: u8 = 0x44;
        told_by("zext_open_table_to_text", &|| {
            // SAFETY: a table of its length, and a string of this frame that owns nothing.
            unsafe {
                let mut text = std::mem::zeroed();
                zext_open_table_to_text(&mut text, std::ptr::from_ref(&later).cast(), len)
            }
        });
        told_by("zext_open_table_from_config", &|| {
            let mut cfg = config_of(&[(PASSWORD, c"a secret")]);
            // SAFETY: a config and a slice of this frame, the one lent and the other owning nothing.
            unsafe {
                let mut table = std::mem::zeroed();
                let lent = wz_capi_pico::z_config_loan(&cfg);
                let made = zext_open_table_from_config(&mut table, lent, 0);
                wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut cfg));
                made
            }
        });
    }
    #[cfg(feature = "multicast-transport")]
    {
        use wz_capi_pico::open_declared::{zext_open, zext_open_options_t, ZEXT_OPEN_START_LATER};
        use wz_capi_pico::Z_CONFIG_LISTEN_KEY;
        // A group that names no interface.
        let refused = [(Z_CONFIG_LISTEN_KEY, c"udp/224.0.0.224:7447")];
        told_by("z_open", &|| open_of(&refused));
        told_by("zext_open", &|| {
            let mut cfg = config_of(&refused);
            // SAFETY: a config moved into the open, an unopened session and options of their size, each
            // of this frame.
            unsafe {
                let mut session: z_owned_session_t = std::mem::zeroed();
                let mut ext: zext_open_options_t = std::mem::zeroed();
                ext.struct_size = std::mem::size_of_val(&ext);
                ext.start = ZEXT_OPEN_START_LATER;
                let moved = wz_capi_pico::z_config_move(&mut cfg);
                zext_open(&mut session, moved, null(), &ext)
            }
        });
        #[cfg(feature = "config-plan")]
        told_by("zext_config_get_plan", &|| {
            use wz_capi_pico::config_plan::{zext_config_get_plan, zext_config_plan_t};
            let mut cfg = config_of(&refused);
            // SAFETY: a config lent and a plan of its size, each of this frame.
            unsafe {
                let mut plan: zext_config_plan_t = std::mem::zeroed();
                plan.struct_size = std::mem::size_of_val(&plan);
                let planned = zext_config_get_plan(wz_capi_pico::z_config_loan(&cfg), &mut plan);
                wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut cfg));
                planned
            }
        });
    }
    #[cfg(feature = "scout")]
    told_by("z_scout", &|| {
        use wz_capi_pico::scout::{z_moved_closure_hello_t, z_scout};
        // Z_CONFIG_MULTICAST_LOCATOR_KEY.
        const LOCATOR: u8 = 0x46;
        let mut cfg = config_of(&[(LOCATOR, c"nowhere")]);
        // SAFETY: a config and a closure that calls nothing, each of this frame and moved into the call.
        unsafe {
            let mut hello: z_moved_closure_hello_t = std::mem::zeroed();
            z_scout(wz_capi_pico::z_config_move(&mut cfg), &mut hello, null())
        }
    });
    unset();
}

/// An endpoint of a pre-shared key that is refused for what it states beside the key, or for half of
/// it, tells the sink over which key, and no value. Turned red by a refusal with no record, one that
/// names another key, or one that holds a value.
#[cfg(all(feature = "tls-mbedtls", feature = "link-tls-psk"))]
#[test]
fn an_endpoint_refused_beside_its_pre_shared_key_tells_the_sink_the_key() {
    use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
    use wz_capi_pico::Z_CONFIG_CONNECT_KEY;

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    const WHOLE: &str = "psk=a1b2c3d4e5f60718293a4b5c6d7e8f90;psk_identity=n4711";
    for (config, over) in [
        (format!("{WHOLE};enable_mtls=true"), "enable_mtls"),
        (
            format!("{WHOLE};root_ca_certificate=/4711"),
            "root_ca_certificate",
        ),
        ("psk_identity=n4711".to_owned(), "psk"),
        ("psk=a1b2".to_owned(), "psk_identity"),
        ("psk=a1b2;psk_identity=n4711".to_owned(), "psk"),
        (format!("{WHOLE};min_tls_version=4711"), "min_tls_version"),
    ] {
        let at = std::ffi::CString::new(format!("tls/127.0.0.1:7447#{config}"))
            .expect("an endpoint holds no NUL");
        let before = kept.messages("session").len();
        assert_eq!(
            open_of(&[(Z_CONFIG_CONNECT_KEY, &at)]),
            Z_ERR_CONFIG_INVALID_VALUE,
            "{config}"
        );
        wz_session_core::diag::flush();
        let told = kept.messages("session").split_off(before);
        let refused = format!(
            "the endpoint tls/127.0.0.1:7447 is refused over its `{over}`: a link of a pre-shared \
             key is made of psk and psk_identity, whole, and of no certificate"
        );
        assert!(told.iter().any(|(_, line)| *line == refused), "{told:?}");
        assert!(
            !told.iter().any(|(_, line)| line.contains("4711")),
            "{told:?}"
        );
        assert!(
            !told.iter().any(|(_, line)| line.contains("a1b2")),
            "{told:?}"
        );
    }
    unset();
}

/// A runtime's document that states limits no reader reads is told them, whether or not the
/// process still takes one, and those it reads are not. Turned red by a door that takes the limit in
/// silence.
#[cfg(feature = "config-document")]
#[test]
fn a_runtimes_document_tells_the_sink_the_limits_no_reader_reads() {
    use wz_capi_pico::config_policy::zext_runtime_limits_apply_document;

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let document = c"{ zext: { limits: { MAX_LOCATOR_LEN: 64, MAX_STATIC_CONNECT: 1 } } }";
    // SAFETY: a NUL-terminated text that lives for the call. Its answer is whether a session of
    // this process has read the limits already.
    let _ = unsafe { zext_runtime_limits_apply_document(document.as_ptr()) };
    wz_session_core::diag::flush();
    assert_eq!(
        kept.messages("session"),
        [(
            ZEXT_LOG_LEVEL_WARN,
            "the runtime's document states limits this build has not: \
             MAX_LOCATOR_LEN, MAX_STATIC_CONNECT"
                .to_owned()
        )]
    );
    unset();
}

/// A document a door refuses is told of once, by the line and the column its reader stopped at and
/// what it stopped over: text that is no JSON5, one that is not UTF-8, a member or a value the build
/// does not take, and what follows the document. The code is one for them all. No record shows any of
/// the document's text, which may be a secret's. CONTROL: the document without a fault is told of
/// by nothing. Turned red by a refusal with no record, by two faults told alike, by a place counted
/// from another line, by a record that quotes the document, or by a cause that has not the line.
#[cfg(feature = "config-document")]
#[test]
fn a_document_refused_tells_the_sink_where_and_over_what() {
    #[cfg(feature = "call-cause")]
    use wz_capi_pico::link_cause::ZEXT_CAUSE_CONFIG;

    use wz_capi_pico::config_policy::zext_config_apply_document;
    use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
    use wz_capi_pico::{
        z_config_default, z_config_drop, z_config_loan_mut, z_config_move, z_owned_config_t,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let told = |text: &[u8]| {
        let text = std::ffi::CString::new(text).expect("a document holds no NUL");
        let before = kept.messages("session").len();
        // SAFETY: a fresh config, live for its calls and dropped once, and a text of the call.
        let code = unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let code = zext_config_apply_document(z_config_loan_mut(&mut cfg), text.as_ptr());
            z_config_drop(z_config_move(&mut cfg));
            code
        };
        let lines = kept.messages("session").split_off(before);
        (
            code,
            lines.into_iter().map(|(_, line)| line).collect::<Vec<_>>(),
        )
    };
    assert_eq!(told(b"{\n  mode: \"client\"\n}"), (Z_OK, vec![]), "CONTROL");
    for (text, at, line) in [
        (
            &b"{\n  mode: \"client\"\n  a4711: 1\n}"[..],
            3,
            "the document is refused at line 3, column 3: , or } after a member is expected there",
        ),
        (
            b"{\n  mode: \"client\"\n}\n\n4711",
            5,
            "the document is refused at line 5, column 1: the end of the document is expected there",
        ),
        (
            b"{\n  mode: \"4711\xff\"\n}",
            2,
            "the document is refused at line 2, column 14: UTF-8 text is expected there",
        ),
        (
            b"{\n  mode: \"client\",\n  a4711: 1\n}",
            3,
            "the document is refused at line 3, column 10: what stands there or just before is \
             none this build takes",
        ),
        (
            b"{\n  mode: \"a4711\"\n}",
            2,
            "the document is refused at line 2, column 16: what stands there or just before is \
             none this build takes",
        ),
    ] {
        let shown = String::from_utf8_lossy(text);
        assert_eq!(
            told(text),
            (Z_ERR_CONFIG_INVALID_VALUE, vec![line.to_owned()]),
            "{shown}"
        );
        #[cfg(feature = "call-cause")]
        assert_eq!(cause(), (ZEXT_CAUSE_CONFIG, at), "{shown}");
        #[cfg(not(feature = "call-cause"))]
        let _: i32 = at;
    }
    unset();
}

/// A config's document whose file is not there, or holds nothing, is told of, and the call's cause is
/// the file's: with the system's number where the system did not read it, which its code, one for any
/// failure of the system's, has not, and with none for an empty one, a document of no place to name.
/// Turned red by a refusal with no record or no number, or by an empty file refused as a document at
/// line 1.
#[cfg(all(feature = "config-document", feature = "call-cause"))]
#[test]
fn a_document_whose_file_is_not_there_or_is_empty_tells_so() {
    use wz_capi_pico::config_policy::zext_config_apply_file;
    use wz_capi_pico::link_cause::ZEXT_CAUSE_FILE;
    use wz_capi_pico::result::{Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SYSTEM_GENERIC};
    use wz_capi_pico::{
        z_config_default, z_config_drop, z_config_loan_mut, z_config_move, z_owned_config_t,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("document-file-told");
    let applied = |path: &std::ffi::CStr| {
        // SAFETY: a fresh config, live for its calls and dropped once, and a path of the call.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let code = zext_config_apply_file(z_config_loan_mut(&mut cfg), path.as_ptr());
            z_config_drop(z_config_move(&mut cfg));
            code
        }
    };
    let absent = files.absent("node.json5");
    assert_eq!(applied(&absent), Z_ERR_SYSTEM_GENERIC);
    let (kind, native) = cause();
    assert_eq!(kind, ZEXT_CAUSE_FILE);
    assert_ne!(native, 0);
    let empty = files.file("empty.json5", "");
    assert_eq!(applied(&empty), Z_ERR_CONFIG_INVALID_VALUE);
    assert_eq!(cause(), (ZEXT_CAUSE_FILE, 0));
    assert_eq!(
        kept.messages("session"),
        [
            format!("the document's file cannot be read (native {native})"),
            "the document's file is empty".to_owned(),
        ]
        .map(|told| (ZEXT_LOG_LEVEL_WARN, told))
    );
    unset();
}

/// What the calling thread's last failure says beside its code: its kind and the number.
#[cfg(feature = "call-cause")]
fn cause() -> (u8, i32) {
    use wz_capi_pico::call_cause::{zext_call_cause_t, zext_call_get_cause};
    // SAFETY: a zeroed struct of the size it states, live for the call.
    unsafe {
        let mut out: zext_call_cause_t = std::mem::zeroed();
        out.struct_size = std::mem::size_of::<zext_call_cause_t>();
        assert_eq!(zext_call_get_cause(&mut out), Z_OK);
        (out.kind, out.native)
    }
}

/// A `tls/` link's material that cannot be read refuses the open by a code that is one for every
/// fault, and the log names the key whose material it was and what of it failed: a file that is not
/// there, of a certificate by its path and of a private key by its key alone, a file that holds no
/// text and a value that is no base64. Turned red by a refusal with no record, one that names another
/// key, or one that shows what a private key's key holds, where the key itself may have been written.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn tls_material_that_cannot_be_read_tells_the_sink_its_key() {
    use wz_capi_pico::result::Z_EINVAL;
    use wz_capi_pico::{
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("tls-material-told");
    let (cert, _) = wz_host_test_support::localhost_cert_key_pem();
    let chain = files.file("chain.pem", &cert);
    let (roots, key) = (files.absent("roots.pem"), files.absent("4711.pem"));
    let path = roots.to_str().expect("a path of the test's own");
    let (at, here) = (c"tls/127.0.0.1:7447", Z_CONFIG_LISTEN_KEY);
    // The kind, and whether the system gave a number.
    const FILE: (u8, bool) = (74, true);
    const CONFIG: (u8, bool) = (73, false);
    let empty = files.file("empty.pem", "");
    let bare = empty.to_str().expect("a path of the test's own");
    for (why, settings, line) in [
        (
            (74, false),
            vec![
                (Z_CONFIG_CONNECT_KEY, at),
                (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, empty.as_c_str()),
            ],
            format!("the key root_ca_certificate names a file that is empty: {bare}"),
        ),
        (
            FILE,
            vec![
                (Z_CONFIG_CONNECT_KEY, at),
                (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, roots.as_c_str()),
            ],
            format!("the key root_ca_certificate names a file that cannot be read: {path}"),
        ),
        (
            FILE,
            vec![
                (here, at),
                (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, chain.as_c_str()),
                (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, key.as_c_str()),
            ],
            "the key listen_private_key names a file that cannot be read".to_owned(),
        ),
        (
            CONFIG,
            vec![
                (Z_CONFIG_CONNECT_KEY, at),
                (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, c"a4711*"),
            ],
            "the key root_ca_certificate_base64 holds no base64 text".to_owned(),
        ),
    ] {
        let before = kept.messages("session").len();
        assert_eq!(open_of(&settings), Z_EINVAL, "{line}");
        #[cfg(feature = "call-cause")]
        {
            let (kind, native) = cause();
            assert_eq!((kind, native != 0), why, "{line}: {native}");
        }
        #[cfg(not(feature = "call-cause"))]
        let _: (u8, bool) = why;
        let told = kept.messages("session").split_off(before);
        assert!(
            told.iter().any(|(_, said)| *said == line),
            "{line}: {told:?}"
        );
        assert!(
            !told.iter().any(|(_, said)| said.contains("4711")),
            "{told:?}"
        );
    }
    unset();
}

/// A `tls/` link's material that is read and holds nothing the TLS library takes refuses the open by
/// the code every fault of it has, and the log names the key it was given by, of the session's or of
/// the endpoint's own config, and what it does not hold, with the library's number after it: a
/// certificate as text of no PEM, as a PEM broken inside, base64-wrapped, and holding a NUL byte; a
/// private key, whose path is not shown; and a pair that is none, by both its keys. Turned red by a
/// refusal that names no key, or another one than the one key at fault.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn tls_material_that_holds_nothing_tells_the_sink_its_key() {
    use wz_capi_pico::result::Z_EINVAL;
    use wz_capi_pico::{
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
        Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY, Z_CONFIG_TLS_ENABLE_MTLS_KEY,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    };

    const NOT_X509: &str = "(tls library: Code(-8576))";
    const NOT_A_KEY: &str = "(tls library: Code(-15616))";
    const NO_PAIR: &str = "(tls library: Code(-16128))";
    const NUL: &str = "(tls config: a PEM holds a NUL byte)";
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("tls-material-holds-nothing");
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    let (_, other) = wz_host_test_support::localhost_cert_key_pem();
    let (chain, own) = (files.file("chain.pem", &cert), files.file("4711.pem", &key));
    let (chain, own) = (chain.as_c_str(), own.as_c_str());
    let other = files.file("4711-other.pem", &other);
    let text = files.file("text.pem", "a note, and no PEM");
    let secret = files.file("4711-text.pem", "a note, and no PEM");
    let (secret, text) = (secret.as_c_str(), text.as_c_str());
    let nul = files.file("nul.pem", "a note\0and no PEM");
    let begin = "-----BEGIN CERTIFICATE-----";
    let broken = files.file(
        "broken.pem",
        &cert.replacen(begin, &format!("{begin}\nAAAA"), 1),
    );
    let shown = |path: &CStr| path.to_str().expect("a path of the test's own").to_owned();
    let (at, listens) = (c"tls/127.0.0.1:7447", Z_CONFIG_LISTEN_KEY);
    let roots = Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY;
    let (presents, proves) = (
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    );
    let mutual = |certificate, private| {
        vec![
            (Z_CONFIG_CONNECT_KEY, at),
            (roots, chain),
            (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"true"),
            (Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY, certificate),
            (Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY, private),
        ]
    };
    let holds_none = |key: &str, path: &CStr, why: &str| {
        let path = shown(path);
        format!(
            "the key {key} names a file that holds no certificate the library reads {why}: {path}"
        )
    };
    let no_key = |key: &str| {
        format!(
            "the key {key} names a file that holds no private key the library reads {NOT_A_KEY}"
        )
    };
    let no_pair = |key: &str, chain: &str| {
        format!(
            "the key {key} names a file that holds a private key that is not the certificate's of {chain} {NO_PAIR}"
        )
    };
    let in_locator = std::ffi::CString::new(format!(
        "tls/127.0.0.1:7447#root_ca_certificate={}",
        shown(text)
    ))
    .expect("no NUL in it");
    let listener = std::ffi::CString::new(format!(
        "tls/127.0.0.1:7447#listen_certificate={};listen_private_key={}",
        shown(chain),
        shown(secret)
    ))
    .expect("no NUL in it");
    for (settings, line) in [
        (
            vec![(Z_CONFIG_CONNECT_KEY, at), (roots, text)],
            holds_none("root_ca_certificate", text, NOT_X509),
        ),
        (
            vec![(Z_CONFIG_CONNECT_KEY, at), (roots, broken.as_c_str())],
            holds_none("root_ca_certificate", &broken, NOT_X509),
        ),
        (
            vec![(Z_CONFIG_CONNECT_KEY, at), (roots, nul.as_c_str())],
            holds_none("root_ca_certificate", &nul, NUL),
        ),
        (
            vec![
                (Z_CONFIG_CONNECT_KEY, at),
                (
                    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
                    c"YSBub3RlLCBhbmQgbm8gUEVN",
                ),
            ],
            format!(
                "the key root_ca_certificate_base64 holds no certificate the library reads {NOT_X509}"
            ),
        ),
        (
            vec![(listens, at), (presents, text), (proves, own)],
            holds_none("listen_certificate", text, NOT_X509),
        ),
        (
            vec![(listens, at), (presents, chain), (proves, secret)],
            no_key("listen_private_key"),
        ),
        (
            vec![(listens, at), (presents, chain), (proves, other.as_c_str())],
            no_pair("listen_private_key", "listen_certificate"),
        ),
        (
            mutual(text, own),
            holds_none("connect_certificate", text, NOT_X509),
        ),
        (mutual(chain, secret), no_key("connect_private_key")),
        (
            mutual(chain, other.as_c_str()),
            no_pair("connect_private_key", "connect_certificate"),
        ),
        (
            vec![(Z_CONFIG_CONNECT_KEY, in_locator.as_c_str())],
            holds_none("root_ca_certificate", text, NOT_X509),
        ),
        (
            vec![(listens, listener.as_c_str())],
            no_key("listen_private_key"),
        ),
    ] {
        let before = kept.messages("session").len();
        assert_eq!(open_of(&settings), Z_EINVAL, "{line}");
        #[cfg(feature = "call-cause")]
        assert_eq!(cause(), (73, 0), "{line}");
        let told = kept.messages("session").split_off(before);
        let named: Vec<_> = told
            .iter()
            .map(|(_, said)| said)
            .filter(|said| said.starts_with("the key "))
            .collect();
        assert_eq!(named, [&line], "{told:?}");
        assert!(
            !told.iter().any(|(_, said)| said.contains("4711")),
            "{told:?}"
        );
    }
    unset();
}

/// Roots given by a file and by a base64 value are each read by itself: the open is refused by the code
/// of any other fault of its material where either holds no certificate, whichever of the two and
/// whether the session's key or the endpoint's own gave it, and the log names that key alone. The
/// CONTROL gives two that hold one, whose open goes on to dial. Turned red by the two taken as one
/// bundle, of which the library passes over the one that holds none.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn roots_of_two_keys_of_which_one_holds_nothing_are_refused_by_that_key() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use wz_capi_pico::result::Z_EINVAL;
    use wz_capi_pico::{
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    };

    const NOTE: &str = "a note, and no PEM";
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("tls-roots-of-two-keys");
    let (cert, _) = wz_host_test_support::localhost_cert_key_pem();
    let (chain, note) = (files.file("chain.pem", &cert), files.file("note.pem", NOTE));
    let wrapped =
        |text: &str| std::ffi::CString::new(STANDARD.encode(text)).expect("no NUL in base64");
    let (whole, empty) = (wrapped(&cert), wrapped(NOTE));
    let own = std::ffi::CString::new(format!(
        "tls/127.0.0.1:1#root_ca_certificate={}",
        note.to_str().expect("a path of the test's own")
    ))
    .expect("no NUL in it");
    let at = c"tls/127.0.0.1:1";
    let (by_file, by_value) = ("root_ca_certificate", "root_ca_certificate_base64");
    for (dialled, file, value, at_fault) in [
        (at, Some(&chain), &empty, Some(by_value)),
        (at, Some(&note), &whole, Some(by_file)),
        (own.as_c_str(), None, &whole, Some(by_file)),
        (at, Some(&chain), &whole, None),
    ] {
        let mut settings = vec![
            (Z_CONFIG_CONNECT_KEY, dialled),
            (
                Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
                value.as_c_str(),
            ),
        ];
        settings.extend(file.map(|path| (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, path.as_c_str())));
        let before = kept.messages("session").len();
        let answered = open_of(&settings);
        assert_eq!(
            answered == Z_EINVAL,
            at_fault.is_some(),
            "{at_fault:?}: {answered}"
        );
        let told = kept.messages("session").split_off(before);
        let named: Vec<_> = told
            .iter()
            .filter_map(|(_, said)| said.strip_prefix("the key ")?.split(' ').next())
            .collect();
        assert_eq!(named, Vec::from_iter(at_fault), "{told:?}");
    }
    unset();
}

/// A `tls/` link whose material the config leaves out is refused as one the build has no link for,
/// and the log names each key it is not made without, by the session's keys and by an endpoint's own:
/// the roots of a dial, a listener's certificate and private key, the one of the two that is missing,
/// the roots a listener asks its clients' certificates by, and a client's pair under `enable_mtls`.
/// Turned red by a key not named, or by one named that the link has or does not read.
#[cfg(all(feature = "peer", feature = "tls-mbedtls"))]
#[test]
fn tls_material_the_config_leaves_out_tells_the_sink_its_key() {
    use wz_capi_pico::{
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_ENABLE_MTLS_KEY,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("tls-material-left-out");
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    let (chain, own) = (files.file("chain.pem", &cert), files.file("own.pem", &key));
    let (chain, own) = (chain.as_c_str(), own.as_c_str());
    let presents = Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY;
    let (at, mutual) = (c"tls/127.0.0.1:1", (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"true"));
    for (settings, keys, end) in [
        (
            vec![(Z_CONFIG_CONNECT_KEY, at)],
            vec!["root_ca_certificate"],
            "dials",
        ),
        (
            vec![(
                Z_CONFIG_CONNECT_KEY,
                c"tls/127.0.0.1:1#verify_name_on_connect=0",
            )],
            vec!["root_ca_certificate"],
            "dials",
        ),
        (
            vec![(Z_CONFIG_LISTEN_KEY, at)],
            vec!["listen_certificate", "listen_private_key"],
            "listens",
        ),
        (
            vec![(Z_CONFIG_LISTEN_KEY, at), (presents, chain)],
            vec!["listen_private_key"],
            "listens",
        ),
        (
            vec![
                (Z_CONFIG_LISTEN_KEY, at),
                (presents, chain),
                (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, own),
                mutual,
            ],
            vec!["root_ca_certificate"],
            "listens",
        ),
        (
            vec![
                (Z_CONFIG_CONNECT_KEY, at),
                (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, chain),
                mutual,
            ],
            vec!["connect_certificate", "connect_private_key"],
            "dials",
        ),
    ] {
        let before = kept.messages("session").len();
        assert_ne!(open_of(&settings), Z_OK, "{keys:?}");
        let told = kept.messages("session").split_off(before);
        let named: Vec<_> = told
            .iter()
            .map(|(_, said)| said.clone())
            .filter(|said| said.starts_with("the key "))
            .collect();
        let wanted: Vec<_> = keys
            .iter()
            .map(|key| {
                format!(
                    "the key {key} is not given: a secure link that {end} is not made without it"
                )
            })
            .collect();
        assert_eq!(named, wanted, "{told:?}");
    }
    unset();
}

/// An open refused over what the config states of a link apart from the session's is told of by the
/// endpoint the statement names, whose link the session never opens. Turned red by a refusal with no
/// record or one that does not name the endpoint.
#[cfg(all(feature = "link-settings", feature = "link-tcp"))]
#[test]
fn a_statement_of_a_link_never_opened_tells_the_sink_its_endpoint() {
    use wz_capi_pico::link_settings::{
        zext_config_set_link_settings, zext_link_settings_default, zext_link_settings_t,
    };
    use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
    use wz_capi_pico::Z_CONFIG_CONNECT_KEY;

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    const DIALLED: &CStr = c"tcp/192.0.2.1:7447";
    let stating = |endpoint: &CStr, state: fn(&mut zext_link_settings_t)| {
        open_stating(&[(Z_CONFIG_CONNECT_KEY, DIALLED)], |config| {
            // SAFETY: a zeroed struct the library fills, and the open's own config, live for the
            // call.
            unsafe {
                let mut settings: zext_link_settings_t = std::mem::zeroed();
                settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
                zext_link_settings_default(&mut settings);
                state(&mut settings);
                assert_eq!(
                    zext_config_set_link_settings(config, endpoint.as_ptr(), &settings),
                    Z_OK
                );
            }
        })
    };
    let elsewhere = stating(c"tcp/192.0.2.9:7447", |settings| settings.lease_ms = 4_000);
    assert_eq!(elsewhere, Z_ERR_CONFIG_INVALID_VALUE);
    let groups = stating(DIALLED, |settings| settings.join_interval_ms = 500);
    assert_eq!(groups, Z_ERR_CONFIG_INVALID_VALUE);
    #[cfg(feature = "call-cause")]
    assert_eq!(cause(), (wz_capi_pico::link_cause::ZEXT_CAUSE_CONFIG, 0));
    assert_eq!(
        kept.messages("session"),
        [
            "z_open: the config states a link to tcp/192.0.2.9:7447 and names no such endpoint",
            "what the config states for the link of endpoint 0 to dial is refused: it states the \
             interval between Joins, which is not for it to state",
        ]
        .map(|line| (ZEXT_LOG_LEVEL_WARN, line.to_owned()))
    );
    unset();
}

/// A group to listen on that names no interface refuses the open, and the log tells the endpoint and
/// what it lacks. Turned red by a refusal with no record.
#[cfg(feature = "multicast-transport")]
#[test]
fn a_group_that_names_no_interface_tells_the_sink_its_endpoint() {
    use wz_capi_pico::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;
    use wz_capi_pico::Z_CONFIG_LISTEN_KEY;

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let group = c"udp/224.0.0.224:7447";
    assert_eq!(
        open_of(&[(Z_CONFIG_LISTEN_KEY, group)]),
        Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
    );
    #[cfg(feature = "call-cause")]
    assert_eq!(
        cause(),
        (wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_ENDPOINT, 0)
    );
    assert_eq!(
        kept.messages("session"),
        [(
            ZEXT_LOG_LEVEL_WARN,
            "z_open: the endpoint udp/224.0.0.224:7447 is refused: a group to listen on names its \
             interface (iface)"
                .to_owned()
        )]
    );
    unset();
}

/// An open refused as an endpoint names keys by a list the config holds none of is told of. Turned
/// red by a refusal with no record.
#[cfg(all(feature = "key-wire-forms", feature = "link-tcp"))]
#[test]
fn a_key_form_with_no_list_tells_the_sink_why() {
    use wz_capi_pico::key_ids::zext_config_set_key_wire_form;
    use wz_capi_pico::result::Z_EINVAL;
    use wz_capi_pico::Z_CONFIG_CONNECT_KEY;

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let at = c"tcp/192.0.2.1:7447";
    let opened = open_stating(&[(Z_CONFIG_CONNECT_KEY, at)], |config| {
        // SAFETY: the open's own config and two texts, live for the call.
        let stated =
            unsafe { zext_config_set_key_wire_form(config, at.as_ptr(), c"shared".as_ptr()) };
        assert_eq!(stated, Z_OK);
    });
    assert_eq!(opened, Z_EINVAL);
    #[cfg(feature = "call-cause")]
    assert_eq!(cause(), (wz_capi_pico::link_cause::ZEXT_CAUSE_CONFIG, 0));
    assert_eq!(
        kept.messages("session"),
        [(
            ZEXT_LOG_LEVEL_WARN,
            "z_open: the open refuses this config: the key-wire form is `shared` and the session \
             was given no key-id dictionary"
                .to_owned()
        )]
    );
    unset();
}

/// A client the application drives whose open returned before its dial was answered closes by itself
/// where the endpoint refuses the dial: the log says so once, with the endpoint and why, and what
/// came of the endpoint is read of the closed session until its program closes it. Turned red by a
/// session that closes in silence, that tells it at each step after, or that answers a read of its
/// endpoint as closed.
#[cfg(all(
    feature = "peer",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "call-cause",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn a_client_whose_dial_is_refused_after_its_open_says_that_it_closes() {
    use streams::{Answers, Streams};
    use world::World;
    use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_REFUSED;
    use wz_capi_pico::result::Z_ERR_SESSION_CLOSED;
    use wz_capi_pico::session_endpoint::{zext_endpoint_facts_t, zext_session_get_endpoint};
    use wz_capi_pico::session_step::zext_session_step;
    use wz_capi_pico::{
        z_config_default, z_owned_config_t, z_owned_session_t, z_session_loan,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let (world, streams) = (World::new(), Streams::new());
    streams.answer_dials(streams.next_session(), Streams::LOCATOR, Answers::Refused);
    // SAFETY: a config of this frame, which the open consumes.
    let mut node = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        streams
            .open_with(
                &world,
                &mut cfg,
                &[
                    (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
                    (Z_CONFIG_CONNECT_TIMEOUT_KEY, c"1000"),
                ],
            )
            .expect("the open waits for no answer")
    };
    let step = |node: &z_owned_session_t| {
        // SAFETY: the session's handle stands until it is released, and no report is asked.
        unsafe { zext_session_step(z_session_loan(node), 0, std::ptr::null_mut()) }
    };
    let endpoint = |node: &z_owned_session_t| {
        // SAFETY: as above, and a struct of its size.
        unsafe {
            let mut facts: zext_endpoint_facts_t = std::mem::zeroed();
            facts.struct_size = std::mem::size_of::<zext_endpoint_facts_t>();
            (
                zext_session_get_endpoint(z_session_loan(node), 0, &mut facts),
                facts,
            )
        }
    };
    let closed = (0..1_000).any(|_| {
        world.advance_ms(100);
        step(&node) == Z_ERR_SESSION_CLOSED
    });
    assert!(closed, "the session closed over its one endpoint");
    assert_eq!(step(&node), Z_ERR_SESSION_CLOSED);
    let ended = kept
        .messages("session")
        .into_iter()
        .filter(|(_, line)| line.starts_with("the session closes"))
        .collect::<Vec<_>>();
    assert_eq!(
        ended,
        [(
            ZEXT_LOG_LEVEL_WARN,
            "the session closes, as no link came of its endpoints; the last was endpoint 0 to \
             dial: link_refused"
                .to_owned()
        )]
    );
    let (read, facts) = endpoint(&node);
    assert_eq!(read, Z_OK, "what came of it is read of the closed session");
    assert_eq!(
        (facts.tries > 0, facts.failed > 0, facts.kind, facts.up),
        (true, true, ZEXT_LINK_CAUSE_REFUSED, false)
    );
    world.close_keeping(&mut node);
    assert_eq!(
        endpoint(&node).0,
        Z_ERR_SESSION_CLOSED,
        "closed by its program"
    );
    World::release(node);
    unset();
}

/// An open whose endpoint refuses the dial tells the library's log why, named by the endpoint,
/// and the record reaches the sink by the open's return, and by the return of the start of a session its
/// open left prepared. Turned red by a refusal kept with no
/// record, or a record left in the ring past the open.
#[cfg(all(
    feature = "peer",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn an_open_refused_by_its_endpoint_tells_the_sink_why() {
    use streams::{Answers, Streams};
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
        z_owned_session_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    };
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let streams = Streams::new();
    streams.answer_dials(streams.next_session(), Streams::LOCATOR, Answers::Refused);
    // SAFETY: a fresh config, moved into the open, and a session the failed open left unopened.
    let opened = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_CONNECT_KEY,
                Streams::LOCATOR.as_ptr()
            ),
            Z_OK
        );
        streams.carry(&mut cfg);
        let mut session: z_owned_session_t = std::mem::zeroed();
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null())
    };
    assert_ne!(opened, Z_OK, "the dial is refused");
    let link = kept.of("link");
    assert!(
        link.iter()
            .any(|seen| seen.level == ZEXT_LOG_LEVEL_WARN && seen.message.starts_with("dial 0: ")),
        "the refusal reached the sink by the open's return: {link:?}"
    );
    #[cfg(feature = "open-declared")]
    {
        use wz_capi_pico::open_declared::{
            zext_open, zext_open_options_t, zext_session_start, ZEXT_OPEN_START_LATER,
        };
        use wz_capi_pico::{z_session_drop, z_session_loan, z_session_move};
        streams.answer_dials(streams.next_session(), Streams::LOCATOR, Answers::Refused);
        // SAFETY: as above, the options of their size, and the session closed once.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let at = Streams::LOCATOR.as_ptr();
            let loaned = z_config_loan_mut(&mut cfg);
            assert_eq!(zp_config_insert(loaned, Z_CONFIG_CONNECT_KEY, at), Z_OK);
            streams.carry(&mut cfg);
            let mut ext: zext_open_options_t = std::mem::zeroed();
            ext.struct_size = std::mem::size_of_val(&ext);
            ext.start = ZEXT_OPEN_START_LATER;
            let mut session: z_owned_session_t = std::mem::zeroed();
            let moved = z_config_move(&mut cfg);
            let opened = zext_open(&mut session, moved, std::ptr::null(), &ext);
            assert_eq!(opened, Z_OK, "prepared, its links not opened");
            let before = kept.of("link").len();
            assert_ne!(zext_session_start(z_session_loan(&session)), Z_OK);
            assert!(
                kept.of("link").len() > before,
                "the refusal reached the sink by the start's return"
            );
            z_session_drop(z_session_move(&mut session));
        }
    }
    unset();
}

/// An advanced publisher or subscriber past those its session holds is refused for want of memory,
/// and the log says why once: by the name of the limit that bounds them and the number it admits.
/// Turned red by a refusal with no record, by one that names the other's limit, or by a declaration
/// that was admitted and told of.
#[cfg(all(
    feature = "advanced",
    feature = "peer",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]
#[test]
fn an_advanced_entity_past_the_sessions_limit_is_told_of_by_the_limits_name() {
    use streams::Streams;
    use world::World;
    use wz_capi_pico::advanced::{
        ze_declare_advanced_publisher, ze_declare_background_advanced_subscriber,
    };
    use wz_capi_pico::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    use wz_capi_pico::{
        z_closure_sample, z_closure_sample_move, z_config_default, z_loaned_sample_t,
        z_owned_config_t, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        Z_CONFIG_LISTEN_KEY,
    };
    use wz_session_core::caps::{MAX_ADVANCED_PUBLISHERS, MAX_ADVANCED_SUBSCRIBERS};

    unsafe extern "C" fn unheard(_: *const z_loaned_sample_t, _: *mut c_void) {}
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: a config of this frame, which the open consumes.
    let node = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        streams
            .open_with(&world, &mut cfg, &[(Z_CONFIG_LISTEN_KEY, Streams::LOCATOR)])
            .expect("a session of the world opens")
    };
    // SAFETY: the session and the key are live for each declaration, and every entity is left to
    // the session, whose close ends it.
    let declare = |subscriber: bool| unsafe {
        let session = z_session_loan(&*node);
        let mut key = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"probe/told".as_ptr()),
            Z_OK
        );
        let key = z_view_keyexpr_loan(&key);
        if subscriber {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(unheard), None, std::ptr::null_mut()),
                Z_OK
            );
            ze_declare_background_advanced_subscriber(
                session,
                key,
                z_closure_sample_move(&mut closure),
                std::ptr::null_mut(),
            )
        } else {
            let mut publisher = std::mem::zeroed();
            ze_declare_advanced_publisher(session, &mut publisher, key, std::ptr::null())
        }
    };
    let told = || {
        wz_session_core::diag::flush();
        let records = kept
            .records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|seen| seen.message.starts_with("an advanced "))
            .map(|seen| seen.message.clone())
            .collect::<Vec<_>>();
        records
    };
    for (subscriber, admitted, message) in [
        (
            false,
            MAX_ADVANCED_PUBLISHERS,
            format!(
                "an advanced publisher is refused: the session holds {MAX_ADVANCED_PUBLISHERS}, \
                 as many as MAX_ADVANCED_PUBLISHERS admits"
            ),
        ),
        (
            true,
            MAX_ADVANCED_SUBSCRIBERS,
            format!(
                "an advanced subscriber is refused: the session holds {MAX_ADVANCED_SUBSCRIBERS}, \
                 as many as MAX_ADVANCED_SUBSCRIBERS admits"
            ),
        ),
    ] {
        let before = told();
        for at in 0..admitted {
            assert_eq!(declare(subscriber), Z_OK, "{at} of {admitted}");
        }
        assert_eq!(told(), before, "those admitted are not told of");
        assert_eq!(declare(subscriber), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(told().last(), Some(&message));
        assert_eq!(told().len(), before.len() + 1, "told once");
    }
    world.close(node);
    unset();
}

/// An open of an endpoint whose metadata asks for what no link of the build gives names each of its
/// keys in the library's log, no value of them, and goes on to dial it; a group's endpoint is told
/// of the same, and of a buffer of its sockets only where the build sizes none, as a scout's always
/// is. CONTROL: the key of its config, told as before. Turned red by a metadata passed
/// over with no word (`EndpointView::tell_unread_metadata`).
#[cfg(all(
    feature = "peer",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn an_endpoint_whose_metadata_no_link_reads_is_told_of_by_its_keys() {
    use streams::Streams;
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
        z_owned_session_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    };
    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let streams = Streams::new();
    // SAFETY: a fresh config, moved into the open, and a session the failed open left unopened.
    let opened = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_CONNECT_KEY,
                c"tcp/192.0.2.1:7447?rel=1;prio=hidden#none=lo".as_ptr()
            ),
            Z_OK
        );
        streams.carry(&mut cfg);
        let mut session: z_owned_session_t = std::mem::zeroed();
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null())
    };
    assert_ne!(opened, Z_OK, "nobody listens at the locator");
    let told = |at: &str| -> Vec<String> {
        kept.messages("session")
            .into_iter()
            .filter(|(level, said)| *level == ZEXT_LOG_LEVEL_WARN && said.contains(at))
            .map(|(_, said)| said)
            .filter(|said| said.contains("passed over"))
            .collect()
    };
    let of =
        |at: &str, key: &str| format!("the endpoint {at}: the key `{key}` is passed over, unread");
    let at = "tcp/192.0.2.1:7447";
    assert_eq!(told(at), ["rel", "prio", "none"].map(|key| of(at, key)));
    assert!(
        kept.of("link")
            .iter()
            .any(|seen| seen.message.starts_with("dial 0: ")),
        "the endpoint was dialled"
    );
    let group = "udp/224.0.0.224:7446";
    let sized = "udp/224.0.0.224:7446?rel=1#iface=lo;so_rcvbuf=65536";
    wz_session_core::group_locator::tell_unread_keys(sized, false);
    wz_session_core::diag::flush();
    // A word longer than every key a `udp/` link reads is told of without its name, as it may be a
    // secret: zenoh-pico's keys are shorter than this one, those of the two capabilities are not.
    let sizes = if cfg!(any(feature = "link-settings", feature = "link-times")) {
        "so_rcvbuf"
    } else {
        "(a word)"
    };
    // A group's sockets take the buffers its endpoint states where the build sizes a link's.
    let mut unread = vec![of(group, "rel")];
    if !cfg!(feature = "link-settings") {
        unread.push(of(group, sizes));
    }
    assert_eq!(told(group), unread);
    let scout = "udp/224.0.0.225:7446";
    let sized = "udp/224.0.0.225:7446?rel=1#iface=lo;so_rcvbuf=65536";
    wz_session_core::group_locator::tell_unread_keys(sized, true);
    wz_session_core::diag::flush();
    assert_eq!(
        told(scout),
        ["rel", sizes].map(|key| of(scout, key)),
        "a scout's sockets are sized by no key"
    );
    unset();
}

/// A session whose endpoint states a name no link reads opens, and the log names it once by the name
/// alone, no value of it: a `tcp/` listener's as a group's, whichever door named the group. The
/// CONTROL is the same endpoint without the name, of which nothing is told. Turned red by an open
/// refused for the name, by one told of it in no record or in two, and by a value told
/// (`wz_session_core::endpoint::EndpointView::admits_keys`). With `link-times`, whose keys are longer
/// than the name: one longer than every key its link reads is told as a word, as it may be a secret.
#[cfg(all(
    target_os = "linux",
    feature = "os-host",
    feature = "peer",
    feature = "multi-thread",
    feature = "link-tcp",
    feature = "link-times",
    feature = "session-groups"
))]
#[test]
fn an_endpoint_with_a_name_no_link_reads_opens_and_the_name_is_told_once() {
    use std::ffi::{CStr, CString};
    use wz_capi_pico::session_groups::zext_config_group;
    use wz_capi_pico::{
        z_close, z_config_default, z_config_loan_mut, z_config_move, z_loaned_config_t, z_open,
        z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move,
        zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY,
    };
    use wz_host_test_support::kept_port::KeptPort;
    type States = unsafe fn(*mut z_loaned_config_t, &CStr) -> ZResult;
    unsafe fn listens(cfg: *mut z_loaned_config_t, endpoint: &CStr) -> ZResult {
        zp_config_insert(cfg, Z_CONFIG_LISTEN_KEY, endpoint.as_ptr())
    }
    unsafe fn joins(cfg: *mut z_loaned_config_t, endpoint: &CStr) -> ZResult {
        zext_config_group(cfg, std::ptr::null(), endpoint.as_ptr(), std::ptr::null())
    }

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let told = |states: States, endpoint: &str| -> Vec<String> {
        let before = kept.messages("session").len();
        let endpoint = CString::new(endpoint).expect("an endpoint holds no NUL");
        // SAFETY: a fresh config, moved into the open, and its session closed and dropped once.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let loaned = z_config_loan_mut(&mut cfg);
            let peer = zp_config_insert(loaned, Z_CONFIG_MODE_KEY, c"peer".as_ptr());
            assert_eq!(peer, Z_OK);
            assert_eq!(states(loaned, &endpoint), Z_OK, "{endpoint:?}");
            let mut session: z_owned_session_t = std::mem::zeroed();
            let opened = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
            assert_eq!(opened, Z_OK, "{endpoint:?}");
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
        }
        wz_session_core::diag::flush();
        let mut said = kept.messages("session").split_off(before);
        assert!(!said.iter().any(|(_, line)| line.contains("hidden")));
        said.retain(|(_, line)| line.contains("the key"));
        said.into_iter().map(|(_, line)| line).collect()
    };
    let port = KeptPort::take();
    let stream = format!("tcp/127.0.0.1:{}", port.port());
    let group = "udp/239.255.77.74:7475";
    for (states, at, config) in [
        (listens as States, stream.as_str(), ""),
        (listens, group, "iface=lo;"),
        (joins, group, "iface=lo;"),
    ] {
        assert_eq!(
            told(states, &format!("{at}#{config}so_nonsense=hidden")),
            [format!(
                "the endpoint {at}: the key `so_nonsense` is passed over, unread"
            )]
        );
        let none = told(states, &format!("{at}#{}", config.trim_end_matches(';')));
        assert!(none.is_empty(), "CONTROL: {none:?}");
    }
    unset();
}

/// An open whose certificate chain no handshake could present says so in the library's log by its
/// return, where its code is the one of every TLS material that makes no channel. Turned red by a
/// refusal of the material kept with no record.
#[cfg(feature = "tls-mbedtls")]
#[test]
fn an_open_whose_chain_no_message_holds_tells_the_sink_why() {
    use wz_capi_pico::result::Z_EINVAL;
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
        z_owned_session_t, zp_config_insert, Z_CONFIG_LISTEN_KEY,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let files = scratch::Scratch::new("tls-chain-told");
    let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
    let chain = files.file("chain.pem", &format!("{}\n", cert.trim_end()).repeat(64));
    let key = files.file("key.pem", &key);
    // SAFETY: a fresh config, moved into the open, and a session the failed open left unopened.
    let opened = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in [
            (Z_CONFIG_LISTEN_KEY, c"tls/127.0.0.1:7447"),
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, &chain),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, &key),
        ] {
            let inserted = zp_config_insert(z_config_loan_mut(&mut cfg), key, value.as_ptr());
            assert_eq!(inserted, Z_OK);
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null())
    };
    assert_eq!(opened, Z_EINVAL);
    let told = kept.messages("session");
    assert!(
        told.iter().any(|(level, message)| {
            *level == ZEXT_LOG_LEVEL_ERROR && message.contains("the certificate chain this end")
        }),
        "the refusal reached the sink by the open's return: {told:?}"
    );
    unset();
}

/// A secret written in a key's place, of the letters a key is written in, is in no record at any
/// level where it is longer than every key its link knows: not of an endpoint refused for it, of one
/// that is dialled past it, of one no reader could cut, nor of a document. CONTROL: a key misspelled is
/// named, and so is what stands in the secret's place. Turned red by a door of the log that names a
/// word of the config's by another judgement than the one of all.
#[cfg(all(feature = "tls-mbedtls", feature = "config-document"))]
#[test]
fn the_records_name_no_word_longer_than_the_keys_of_its_link() {
    use wz_capi_pico::config_policy::zext_config_apply_document;
    use wz_capi_pico::log_sink::ZEXT_LOG_LEVEL_TRACE;
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
        z_owned_session_t, z_session_drop, z_session_move, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_TRACE), Z_OK);
    let every = || -> Vec<String> {
        wz_session_core::diag::flush();
        let seen = kept.records.lock().expect("the records");
        seen.iter().map(|seen| seen.message.clone()).collect()
    };
    // The records of an open of `endpoint` with `document`, whatever it answers.
    let records = |endpoint: &str, document: &str| {
        let text = |text: &str| std::ffi::CString::new(text).expect("no NUL");
        let before = every().len();
        // SAFETY: a fresh config, moved into the open, texts live for their calls, and a session let
        // go of once, or left unopened by the failed open.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let loaned = z_config_loan_mut(&mut cfg);
            let applied = zext_config_apply_document(loaned, text(document).as_ptr());
            assert_eq!(applied, Z_OK, "{document}");
            let inserted = zp_config_insert(loaned, Z_CONFIG_CONNECT_KEY, text(endpoint).as_ptr());
            assert_eq!(inserted, Z_OK, "{endpoint}");
            let mut session: z_owned_session_t = std::mem::zeroed();
            if z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                z_session_drop(z_session_move(&mut session));
            }
        }
        every().split_off(before)
    };
    let shown = |records: &[String], word: &str| records.iter().any(|one| one.contains(word));

    let mut told = Vec::new();
    for word in [
        "a_secret_of_small_letters_and_of_no_digit",
        &"s".repeat(150),
    ] {
        for endpoint in [
            format!("tls/127.0.0.1:1#{word}=1"),
            format!("tls/127.0.0.1:1#enable_mtls=true;{word}=1"),
            format!("dtls/127.0.0.1:1#{word}=1"),
            format!("tcp/127.0.0.1:1#{word}=1"),
            format!("tcp/127.0.0.1:1?{word}=1"),
            format!("tcp/127.0.0.1#{word}=1"),
        ] {
            let records = records(&endpoint, "{}");
            if shown(&records, word) {
                told.push(endpoint);
            } else {
                let named = shown(&records, "(a word)") || shown(&records, "<no name, ");
                assert!(
                    named || endpoint.contains('?'),
                    "CONTROL: {endpoint}: {records:?}"
                );
            }
        }
        let document = format!("{{ transport: {{ unicast: {{ {word}: 1 }} }} }}");
        if shown(&records("tcp/127.0.0.1:1", &document), word) {
            told.push(document);
        }
    }
    // Shorter than the longest key of a `tls/` link, and longer than any of a `dtls/` one, which
    // the waits an endpoint states of its link are not.
    #[cfg(all(feature = "link-dtls", not(feature = "link-times")))]
    if shown(
        &records("dtls/127.0.0.1:1#a_shorter_secret=1", "{}"),
        "a_shorter_secret",
    ) {
        told.push("dtls: a_shorter_secret".to_owned());
    }
    assert_eq!(told, [] as [String; 0]);
    let misspelled = records("tls/127.0.0.1:1#enable_mlts=true", "{}");
    assert!(
        shown(&misspelled, "`enable_mlts`"),
        "CONTROL: {misspelled:?}"
    );
    unset();
}

/// At the level that tells the most, nothing the library logs of a `dtls/` or a `tls/` endpoint of a
/// pre-shared key holds the key, as the hex the endpoint states or as its bytes: not of a session
/// that opened and carried a put, not of a dial refused for another key or answered by no one, and not
/// of an endpoint refused for what stands beside its key. CONTROL: a record names an endpoint, or
/// nothing here was told of them. Turned red by a record that writes an endpoint's config or its
/// material. A build of one thread opens no session with a listener of its own process.
#[cfg(all(
    target_os = "linux",
    feature = "link-dtls",
    feature = "peer",
    feature = "multi-thread"
))]
#[test]
fn no_record_at_any_level_holds_the_key_of_an_endpoint() {
    use wz_capi_pico::log_sink::ZEXT_LOG_LEVEL_TRACE;
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_close, z_config_default, z_config_loan_mut,
        z_config_move, z_open, z_owned_bytes_t, z_owned_config_t, z_owned_session_t, z_put,
        z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    };
    use wz_host_test_support::kept_port::KeptPort;
    use wz_host_test_support::socket_place::{datagram_port_at, own_address};

    const KEY: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
    const OTHER_KEY: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f91";
    /// What of either key a record would show: the hex of its first bytes, and those bytes as a
    /// list, in tens or in hex.
    const SHOWN: [&str; 3] = ["a1b2c3d4", "161, 178, 195", "a1, b2, c3"];

    /// The session of the one endpoint `at`, or its open's refusal.
    fn open(key: u8, at: &str) -> Result<z_owned_session_t, ZResult> {
        let at = std::ffi::CString::new(at).expect("an endpoint holds no NUL");
        // SAFETY: a fresh config, moved into the open, and a session handed on only once opened.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let inserted = zp_config_insert(z_config_loan_mut(&mut cfg), key, at.as_ptr());
            assert_eq!(inserted, Z_OK);
            let mut session: z_owned_session_t = std::mem::zeroed();
            match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
                Z_OK => Ok(session),
                refused => Err(refused),
            }
        }
    }

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_TRACE), Z_OK);
    for scheme in ["dtls", "tls"] {
        let keyed = |at: &str, key: &str| format!("{scheme}/{at}#psk={key};psk_identity=n");
        let (kept, nobody) = (KeptPort::take(), KeptPort::take());
        let address = own_address();
        let listen_at = match scheme {
            "dtls" => format!("{address}:0"),
            _ => format!("127.0.0.1:{}", kept.port()),
        };
        let mut listener =
            open(Z_CONFIG_LISTEN_KEY, &keyed(&listen_at, KEY)).expect("the listener opens");
        let port = match scheme {
            "dtls" => format!("{address}:{}", datagram_port_at(address)),
            _ => listen_at,
        };
        let mut client = open(Z_CONFIG_CONNECT_KEY, &keyed(&port, KEY)).expect("the dial opens");
        // SAFETY: sessions of this frame, closed and let go of once.
        unsafe {
            let mut key: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/log".as_ptr()),
                Z_OK
            );
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"told".as_ptr()), Z_OK);
            let put = z_put(
                z_session_loan(&client),
                z_view_keyexpr_loan(&key),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            );
            assert_eq!(put, Z_OK);
        }
        // A `dtls/` dial that no one answers waits for its budget of the host's time.
        if scheme == "tls" {
            for (at, why) in [
                (keyed(&port, OTHER_KEY), "another key"),
                (
                    keyed(&format!("127.0.0.1:{}", nobody.port()), KEY),
                    "no listener",
                ),
            ] {
                assert!(open(Z_CONFIG_CONNECT_KEY, &at).is_err(), "{why}");
            }
        }
        for beside in [
            format!("psk={KEY}"),
            format!("pks={KEY};psk_identity=n"),
            KEY.to_string(),
            format!("psk_identity=n;{KEY}"),
            format!("{KEY}==;psk_identity=n"),
            format!("psk={KEY}zz;psk_identity=n"),
            format!("psk={KEY};psk_identity=n;min_tls_version=1.1"),
            format!("psk_identity=n;psk={KEY};psk={KEY};unheard_of={KEY}"),
        ] {
            for role in [Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY] {
                // Refused or not, what is told of it is what is read below.
                if let Ok(mut session) = open(role, &format!("{scheme}/127.0.0.1:0#{beside}")) {
                    // SAFETY: a session of this frame, closed and let go of once.
                    unsafe { z_session_drop(z_session_move(&mut session)) };
                }
            }
        }
        for session in [&mut client, &mut listener] {
            // SAFETY: a session of this frame, closed and let go of once.
            unsafe {
                z_close(z_session_loan_mut(session), std::ptr::null());
                z_session_drop(z_session_move(session));
            }
        }
    }
    wz_session_core::diag::flush();
    unset();
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let records = kept.records.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(
        records.iter().any(|seen| seen.message.contains("tls/")),
        "CONTROL: {records:?}"
    );
    for seen in records.iter() {
        let message = seen.message.to_lowercase();
        assert!(!SHOWN.iter().any(|part| message.contains(part)), "{seen:?}");
    }
}

/// In sessions the application drives, every record is handed on their drive thread, the end of
/// the dialler's link among them, which the listener's close makes and the dialler's step writes
/// and hands on. Turned red by a delivery on a thread of the library, a step that hands nothing
/// on, or a link's end that tells the sink nothing.
#[cfg(all(
    feature = "peer",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]
#[test]
fn in_sessions_the_application_drives_records_are_handed_on_their_drive_thread() {
    use streams::Streams;
    use world::{Node, World};
    use wz_capi_pico::{
        z_config_default, z_owned_config_t, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    };

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let world = World::new();
    let streams = Streams::new();
    let open = |key: u8| -> Node {
        // SAFETY: a config of this frame, which the open consumes.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            streams
                .open_with(&world, &mut cfg, &[(key, Streams::LOCATOR)])
                .expect("a session of the world opens")
        }
    };
    let listener = open(Z_CONFIG_LISTEN_KEY);
    let dialler = open(Z_CONFIG_CONNECT_KEY);
    world.until("the dialler's link to come up", || {
        world.faces_up(&dialler) == 1
    });
    world.close(listener);
    // A build that keeps no row of its links has no locator to name the ended link by.
    let ended = if cfg!(feature = "connectivity") {
        format!("link to {} ended: ", Streams::LOCATOR.to_string_lossy())
    } else {
        "a link ended: closed by the peer".to_owned()
    };
    world.until("the link's end to reach the sink on a step", || {
        kept.of("link")
            .iter()
            .any(|seen| seen.message.starts_with(&ended))
    });
    let here = std::thread::current().id();
    let records = kept
        .records
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for seen in &records {
        assert_eq!(seen.thread, here, "handed on another thread: {seen:?}");
    }
    world.close(dialler);
    unset();
}

/// A message put to the key over a multicast group: the sender is told SENT, a plain subscriber of
/// the other member hears each piece, and the endpoint bound there receives none of it, which the
/// sink is told once, with the channel's key, however many pieces and messages come. A put of the
/// session's own on that key is not told of. Turned red by a binding that says nothing or says it
/// of each piece, by one whose subscribers are handed the session's own samples, and by one that
/// takes a group's sample as a node's.
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity",
    feature = "locality-options-sub",
    feature = "config-policy",
    feature = "peer",
    feature = "link-udp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn a_bound_endpoint_passes_over_a_group_s_samples_and_tells_the_sink_once() {
    use streams::Streams;
    use world::{Node, World};
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::transfer_endpoint::{
        zext_owned_transfer_endpoint_t, zext_transfer_endpoint_bind, zext_transfer_endpoint_drive,
        zext_transfer_endpoint_drop, zext_transfer_endpoint_event_t, zext_transfer_endpoint_loan,
        zext_transfer_endpoint_move, zext_transfer_endpoint_new_in,
        zext_transfer_endpoint_next_event, zext_transfer_endpoint_options_t,
        zext_transfer_endpoint_send, zext_transfer_endpoint_shape_t, zext_transfer_recipient_t,
        ZEXT_TRANSFER_END_SENT, ZEXT_TRANSFER_EVENT_RECEIVER_ENDED,
    };
    use wz_capi_pico::zid::z_id_t;
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_config_default, z_config_loan_mut, z_declare_subscriber, z_loaned_sample_t,
        z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_subscriber_t, z_put,
        z_session_loan, z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t, Z_CONFIG_LISTEN_KEY,
    };

    const GROUP: &CStr = c"udp/239.20.0.1:7447#iface=lan7";
    const STREAM: &CStr = c"demo/group/stream";
    const READY: &CStr = c"demo/group/ready";
    const PROTOCOL: &CStr = cr#"{"name":"streamed","transfer":{
        "layouts":{"part":{"record":[
            {"name":"id","bytes":1},{"name":"bytes","bytes":4},{"name":"from","bytes":4}]}},
        "channels":{"parts":{"layout":"part","classes":{
            "piece":{"roles":{"id":"id","total":"bytes","offset":"from"}}}}}}}"#;
    const PLACE_BYTES: usize = 64;
    const MESSAGE: [u8; 25] = [7; 25];
    const PIECES: usize = 3;

    unsafe extern "C" fn count(_: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context is a count that outlives the subscriber.
        unsafe { &*context.cast_const().cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    unsafe fn view_of(key: &'static CStr) -> z_view_keyexpr_t {
        let mut view = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        view
    }

    unsafe fn counts(node: &Node, key: &'static CStr, heard: &AtomicUsize) -> z_owned_subscriber_t {
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        let context = std::ptr::from_ref(heard).cast_mut().cast();
        assert_eq!(
            z_closure_sample(&mut closure, Some(count), None, context),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&**node),
                &mut subscriber,
                z_view_keyexpr_loan(&view_of(key)),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        subscriber
    }

    unsafe fn put(node: &Node, key: &'static CStr) {
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, c"plain".as_ptr()), Z_OK);
        assert_eq!(
            z_put(
                z_session_loan(&**node),
                z_view_keyexpr_loan(&view_of(key)),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            ),
            Z_OK
        );
    }

    unsafe fn bound(node: &Node, me: u64, storage: &mut [u8]) -> zext_owned_transfer_endpoint_t {
        let shape = zext_transfer_endpoint_shape_t {
            messages: 1,
            receivers: 1,
            places: 1,
            place_bytes: PLACE_BYTES,
            ..zext_transfer_endpoint_shape_t::default()
        };
        let options = zext_transfer_endpoint_options_t {
            me,
            piece_bytes: 10,
            continues: 1,
            ..zext_transfer_endpoint_options_t::default()
        };
        let mut this: zext_owned_transfer_endpoint_t = std::mem::zeroed();
        assert_eq!(
            zext_transfer_endpoint_new_in(
                &mut this,
                storage.as_mut_ptr(),
                storage.len(),
                &shape,
                PROTOCOL.as_ptr(),
                &options,
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let keys = [STREAM.as_ptr()];
        assert_eq!(
            zext_transfer_endpoint_bind(
                zext_transfer_endpoint_loan(&this),
                z_session_loan(&**node),
                keys.as_ptr(),
                keys.len(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        this
    }

    // The end each receiver had of the messages sent since the last read; any other event is given
    // as its kind.
    unsafe fn events(this: &zext_owned_transfer_endpoint_t) -> (Vec<u8>, Vec<u8>) {
        let (mut ends, mut kinds) = (Vec::new(), Vec::new());
        let mut event = zext_transfer_endpoint_event_t::default();
        while zext_transfer_endpoint_next_event(zext_transfer_endpoint_loan(this), &mut event)
            == Z_OK
        {
            kinds.push(event.kind);
            if event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED {
                ends.push(event.end);
            }
        }
        (ends, kinds)
    }

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let told = || -> Vec<(u8, String)> {
        wz_session_core::diag::flush();
        let mut told = kept.messages("session");
        told.retain(|(_, message)| message.contains("came over a multicast group"));
        told
    };
    let [ready, heard, crossed] = [const { AtomicUsize::new(0) }; 3];
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: each handle is made here and let go of once, the endpoints before their sessions;
    // the counts, the storages and the message outlive them.
    unsafe {
        let open = || -> Node {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zext_config_set_policy(
                    z_config_loan_mut(&mut cfg),
                    c"local-subscriber".as_ptr(),
                    c"on".as_ptr(),
                ),
                Z_OK
            );
            streams
                .open_with(&world, &mut cfg, &[(Z_CONFIG_LISTEN_KEY, GROUP)])
                .expect("a member opens")
        };
        let (from, to) = (open(), open());
        let mut hears = [
            counts(&to, READY, &ready),
            counts(&to, STREAM, &heard),
            counts(&from, STREAM, &crossed),
        ];
        let mut storages = [[0u8; PLACE_BYTES]; 2];
        let [sends, receives] = &mut storages;
        let mut receiver = bound(&to, 2, receives);
        world.every_until(
            "a put of one member to reach the other",
            100,
            || put(&from, READY),
            || ready.load(Ordering::SeqCst) > 0,
        );

        // Of the session's own to its endpoint and of a group to the other member, which has none
        // bound yet to tell of it.
        put(&to, STREAM);
        world.until("a put to reach both members", || {
            [&heard, &crossed].map(|heard| heard.load(Ordering::SeqCst)) == [1, 1]
        });
        assert_eq!(told(), [], "a sample of the session's own");

        let mut sender = bound(&from, 1, sends);
        for sent in 1..=2 {
            let recipients = [zext_transfer_recipient_t {
                number: 2,
                node: z_id_t { id: [0; 16] },
            }];
            assert_eq!(
                zext_transfer_endpoint_send(
                    zext_transfer_endpoint_loan(&sender),
                    MESSAGE.as_ptr(),
                    MESSAGE.len(),
                    1,
                    recipients.as_ptr(),
                    recipients.len(),
                    core::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert_eq!(
                zext_transfer_endpoint_drive(
                    zext_transfer_endpoint_loan(&sender),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert_eq!(events(&sender).0, [ZEXT_TRANSFER_END_SENT]);
            world.until("the group to carry each piece", || {
                heard.load(Ordering::SeqCst) == 1 + sent * PIECES
            });
            assert_eq!(events(&receiver).1, [], "none of a group is received");
            let told = told();
            assert_eq!(told.len(), 1, "after {sent} message(s): {told:?}");
            let (level, message) = &told[0];
            assert_eq!(*level, ZEXT_LOG_LEVEL_WARN);
            assert!(message.contains("demo/group/stream"), "{message}");
        }

        zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut sender));
        zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut receiver));
        for subscriber in &mut hears {
            z_subscriber_drop(z_subscriber_move(subscriber));
        }
        world.close(from);
        world.close(to);
    }
    unset();
}

/// On a listening session no node has dialled, a write is `Z_OK` and its own report alone reads no
/// route; a write addressed to a node no link reaches, by a destination or in a set, and a get are
/// told to the sink at the first of each kind and at each doubling, by no id and no key; and a get's
/// report counts no send. The CONTROL is a node that dialled: the write then reads sent, the get is
/// asked of it, and neither is told of. Turned red by a write that reads sent with no link up, by a
/// line for each call or for none, and by one that names a node or a key.
#[cfg(all(
    feature = "publication-fallback",
    feature = "config-policy",
    feature = "peer",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn a_put_or_a_get_that_reaches_no_node_is_told_and_seldom() {
    use streams::Streams;
    use world::{Node, World};
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::get_end::{zext_get, zext_get_options_t};
    use wz_capi_pico::link_report::zext_link_report_t;
    use wz_capi_pico::log_sink::ZEXT_LOG_LEVEL_INFO;
    use wz_capi_pico::publication::{
        zext_put, zext_put_options_t, zext_send_outcome_t, zext_send_report_t, ZEXT_SEND_NO_ROUTE,
        ZEXT_SEND_SENT,
    };
    use wz_capi_pico::zid::z_id_t;
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_reply, z_closure_reply_move,
        z_config_default, z_config_loan_mut, z_owned_bytes_t, z_owned_closure_reply_t,
        z_owned_config_t, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t,
    };

    const KEY: &CStr = c"demo/nobody/there";
    const NOBODY: z_id_t = z_id_t { id: [0xee; 16] };

    unsafe fn key() -> z_view_keyexpr_t {
        let mut view = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
        view
    }

    unsafe fn put(node: &Node, stated: zext_put_options_t) -> (ZResult, zext_send_outcome_t) {
        let mut report: zext_send_report_t = std::mem::zeroed();
        report.struct_size = std::mem::size_of::<zext_send_report_t>();
        let stated = zext_put_options_t {
            report: &mut report,
            ..stated
        };
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, c"v".as_ptr()), Z_OK);
        let code = zext_put(
            z_session_loan(&**node),
            z_view_keyexpr_loan(&key()),
            z_bytes_move(&mut payload),
            std::ptr::null(),
            &stated,
        );
        (code, report.outcome)
    }

    // How many sends the get's report counts, those past its room among them.
    unsafe fn get(node: &Node) -> usize {
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(&mut closure, None, None, std::ptr::null_mut()),
            Z_OK
        );
        let mut report: zext_link_report_t = std::mem::zeroed();
        report.struct_size = std::mem::size_of::<zext_link_report_t>();
        let stated = zext_get_options_t {
            link_report: &mut report,
            ..zext_get_options_t::default()
        };
        assert_eq!(
            zext_get(
                z_session_loan(&**node),
                z_view_keyexpr_loan(&key()),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
                &stated,
            ),
            Z_OK
        );
        report.count + report.past_capacity
    }

    let _alone = alone();
    let kept = Kept::leaked();
    set(kept);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_INFO), Z_OK);
    let told = |what: &str| -> Vec<(u8, String)> {
        wz_session_core::diag::flush();
        let mut told = kept.messages("session");
        told.retain(|(_, message)| message.contains(what));
        told
    };
    let (unreached, unasked) = (
        || told("addressed to a node no link reaches"),
        || told("had no node to ask"),
    );
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: each handle is made here and let go of once; what the options point at outlives the
    // call they are handed to.
    unsafe {
        let config = || {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zext_config_set_policy(
                    z_config_loan_mut(&mut cfg),
                    c"targeted-publication".as_ptr(),
                    c"on".as_ptr(),
                ),
                Z_OK
            );
            cfg
        };
        let listener = streams.open_listening(&world, &mut config());
        let plain = zext_put_options_t::default;
        assert_eq!(put(&listener, plain()), (Z_OK, ZEXT_SEND_NO_ROUTE));
        assert_eq!(unreached(), [], "addressed to nobody");

        for made in 0..5 {
            let stated = match made {
                0 => zext_put_options_t {
                    destination: &NOBODY,
                    ..plain()
                },
                _ => zext_put_options_t {
                    targets: &NOBODY,
                    target_count: 1,
                    ..plain()
                },
            };
            assert_eq!(
                put(&listener, stated),
                (Z_OK, ZEXT_SEND_NO_ROUTE),
                "write {made}"
            );
            assert_eq!(get(&listener), 0, "get {made}: asked nobody");
        }
        for (told, level) in [
            (unreached(), ZEXT_LOG_LEVEL_WARN),
            (unasked(), ZEXT_LOG_LEVEL_INFO),
        ] {
            assert_eq!(
                told.len(),
                3,
                "the first, the second and the fourth: {told:?}"
            );
            for ((at, message), so_far) in told.iter().zip([1, 2, 4]) {
                assert_eq!(*at, level, "{message}");
                assert!(message.ends_with(&format!("{so_far} so far")), "{message}");
                assert!(
                    !message.contains("eeee") && !message.contains("demo"),
                    "{message}"
                );
            }
        }

        let dialler = streams.open_dialling(&world, &mut config());
        world.until("the link", || world.faces_up(&listener) == 1);
        assert_eq!(put(&listener, plain()), (Z_OK, ZEXT_SEND_SENT), "CONTROL");
        for _ in 0..4 {
            assert_eq!(get(&listener), 1, "CONTROL");
        }
        assert_eq!((unreached().len(), unasked().len()), (3, 3), "CONTROL");
        world.close(dialler);
        world.close(listener);
    }
    unset();
}
