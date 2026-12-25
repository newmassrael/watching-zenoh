// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions of this library on the host's links, driven through its doors as a C program drives
//! them: what the files of `files/` share. They run on the time of the test ([`ProgramTime`]), so
//! a link comes up, carries a put and stays however long the host stands still in between.
#![allow(dead_code)]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use base64::{engine::general_purpose, Engine};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_subscriber, z_loaned_sample_t, z_loaned_session_t, z_open, z_owned_bytes_t,
    z_owned_config_t, z_owned_session_t, z_owned_slice_t, z_owned_subscriber_t, z_put,
    z_sample_payload, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_subscriber_move,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, ZResult, Z_OK,
};
use wz_host_test_support::stall::until;

use super::program_time::ProgramTime;

/// What every put of a test carries, and what a subscriber must receive byte for byte.
const PAYLOAD: &CStr = c"one-sample-across-the-link";

/// A config of `entries`, each a key and its value, whose session runs on `time`.
pub(crate) fn config(time: &ProgramTime, entries: &[(u8, CString)]) -> z_owned_config_t {
    // SAFETY: a config made here, and C strings.
    let mut cfg = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in entries {
            let stated = zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr());
            assert_eq!(stated, Z_OK, "{key}: {value:?}");
        }
        cfg
    };
    time.rule(&mut cfg);
    cfg
}

/// `text` as a config value.
pub(crate) fn value(text: &str) -> CString {
    CString::new(text).expect("a config value holds no NUL")
}

/// `pem` as the value of a key that takes its material inline.
pub(crate) fn base64_of(pem: &str) -> CString {
    value(&general_purpose::STANDARD.encode(pem))
}

/// What `call` answers, `time` passing while it runs: for a call that ends only when a budget of its
/// own does, so how fast the time passes decides nothing.
pub(crate) fn while_time_passes<T>(time: &ProgramTime, call: impl FnOnce() -> T) -> T {
    /// Says the call is over, though it panicked.
    struct Over<'a>(&'a AtomicBool);
    impl Drop for Over<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _over = Over(&over);
        scope.spawn(|| {
            until("the call to end", || {
                time.advance_ms(10);
                over.load(Ordering::SeqCst)
            });
        });
        call()
    })
}

/// A session, closed when this is dropped.
pub(crate) struct Opened(z_owned_session_t);

impl Opened {
    /// The session `cfg` opens, or the code its open is refused with.
    pub(crate) fn asked(mut cfg: z_owned_config_t) -> Result<Self, ZResult> {
        // SAFETY: a config of the caller's, which the open consumes.
        unsafe {
            let mut session: z_owned_session_t = std::mem::zeroed();
            match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
                Z_OK => Ok(Self(session)),
                refused => Err(refused),
            }
        }
    }

    /// The session `cfg` opens, which is `what`.
    pub(crate) fn of(cfg: z_owned_config_t, what: &str) -> Self {
        Self::asked(cfg).unwrap_or_else(|code| panic!("{what} does not open: {code}"))
    }

    /// The session's loan.
    pub(crate) fn loan(&self) -> *const z_loaned_session_t {
        // SAFETY: the session this owns, live.
        unsafe { z_session_loan(&self.0) }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: the session this owns, closed and let go of once.
        unsafe {
            z_close(z_session_loan_mut(&mut self.0), std::ptr::null());
            z_session_drop(z_session_move(&mut self.0));
        }
    }
}

/// What a subscriber was handed: how many samples of [`PAYLOAD`], and how many of anything else.
#[derive(Default)]
struct Heard {
    puts: AtomicUsize,
    others: AtomicUsize,
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: what the closure holds, and the sample of the call, whose copy is let go of here.
    unsafe {
        let heard = &*context.cast_const().cast::<Heard>();
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        let read = z_bytes_to_slice(z_sample_payload(sample), &mut slice) == Z_OK && {
            let loaned = z_slice_loan(&slice);
            let data = z_slice_data(loaned);
            !data.is_null()
                && std::slice::from_raw_parts(data, z_slice_len(loaned)) == PAYLOAD.to_bytes()
        };
        z_slice_drop(z_slice_move(&mut slice));
        let count = if read { &heard.puts } else { &heard.others };
        count.fetch_add(1, Ordering::SeqCst);
    }
}

unsafe extern "C" fn let_go(context: *mut c_void) {
    // SAFETY: the closure's own count of the `Arc`, given back once.
    drop(unsafe { Arc::from_raw(context.cast_const().cast::<Heard>()) });
}

/// The view of `key`, which stands while the text does.
unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    view
}

/// A subscriber that counts what it is handed, undeclared when this is dropped, before its session.
pub(crate) struct Subscriber<'session> {
    heard: Arc<Heard>,
    declared: z_owned_subscriber_t,
    _of: &'session Opened,
}

impl<'session> Subscriber<'session> {
    pub(crate) fn of(session: &'session Opened, key: &CStr) -> Self {
        let heard = Arc::new(Heard::default());
        // SAFETY: the closure and the subscriber are locals handed on by move, and the session and
        // the key stand for the call.
        unsafe {
            let mut closure = std::mem::zeroed();
            let context = Arc::into_raw(heard.clone()).cast_mut().cast();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_sample), Some(let_go), context),
                Z_OK
            );
            let mut declared: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    session.loan(),
                    &mut declared,
                    z_view_keyexpr_loan(&view(key)),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            Self {
                heard,
                declared,
                _of: session,
            }
        }
    }

    /// Whether a sample came. Each held the payload put, byte for byte.
    fn heard(&self) -> bool {
        let others = self.heard.others.load(Ordering::SeqCst);
        assert_eq!(others, 0, "samples of another payload than {PAYLOAD:?}");
        self.heard.puts.load(Ordering::SeqCst) > 0
    }
}

impl Drop for Subscriber<'_> {
    fn drop(&mut self) {
        // SAFETY: the subscriber this owns, undeclared once.
        unsafe { z_undeclare_subscriber(z_subscriber_move(&mut self.declared)) };
    }
}

/// A put on `key` of `session` reaches every one of `subscribers`. It is made until it does: the
/// session hears of a subscriber behind its declaration, and routes a put it made before that to no
/// one.
pub(crate) fn a_put_reaches(session: &Opened, key: &CStr, subscribers: &[&Subscriber<'_>]) {
    until(format_args!("the put on {key:?}"), || {
        // SAFETY: the payload is a local moved in, and the session and the key stand for the calls.
        unsafe {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, PAYLOAD.as_ptr()), Z_OK);
            let put = z_put(
                session.loan(),
                z_view_keyexpr_loan(&view(key)),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            );
            assert_eq!(put, Z_OK, "a put on {key:?}");
        }
        subscribers.iter().all(|one| one.heard())
    });
}

/// A session listening on `listen` hears a put of one that dials `connect`: one sample across one
/// link, the link the only thing the tests that ask it vary.
pub(crate) fn a_sample_crosses(listen: &str, connect: &str) {
    use wz_capi_pico::{Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};

    let time = ProgramTime::new();
    let open = |key, at: &str| Opened::of(config(&time, &[(key, value(at))]), at);
    let listener = open(Z_CONFIG_LISTEN_KEY, listen);
    let hears = Subscriber::of(&listener, c"demo/link");
    let dialler = open(Z_CONFIG_CONNECT_KEY, connect);
    a_put_reaches(&dialler, c"demo/link", &[&hears]);
}
