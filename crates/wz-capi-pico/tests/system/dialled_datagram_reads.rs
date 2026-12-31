// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! How often a session that dialled a `udp/` port asks the host for a datagram, counted at the call
//! itself: this executable defines the `recvmsg`, `poll` and `epoll_wait` its library calls, which
//! is why the file is one of its own, and each goes on to the host by a call of another name.
//!
//! The library's read task waits on the sockets of its links, so a datagram that came alone is one
//! wait and one receive: a receive behind it only says what the wait after it says again. The
//! simulated world counts an owner's receives alone (`wz-capi-coop`'s `tests::owned_faces`), as it
//! turns no read task that waits; here both readers of a build are the threads the library makes.
#![cfg(target_os = "linux")]
#![cfg(all(
    feature = "peer",
    feature = "multi-thread",
    feature = "link-udp",
    feature = "udp-listen",
    feature = "concurrent-reads",
    feature = "config-policy"
))]

use wz_test_panics as _;

use std::ffi::{c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};

use wz_capi_pico::config_policy::zext_config_set_policy;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_sample_t, z_open,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_put, z_put_options_default,
    z_put_options_t, z_session_drop, z_session_loan, z_session_move, z_subscriber_move,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::socket_place::{datagram_port_at, own_address};
use wz_host_test_support::stall::until;

/// The receives made on the dialled link's socket, the one of the process that names a peer: those
/// that took a datagram and those that found none.
static TOOK: AtomicUsize = AtomicUsize::new(0);
static FOUND_NONE: AtomicUsize = AtomicUsize::new(0);
/// The thread that took the last datagram off that socket, and whether it made a wait since.
static READER: AtomicI32 = AtomicI32::new(0);
static WAITS: AtomicBool = AtomicBool::new(false);

/// The calling thread begins a wait.
fn waits() {
    // SAFETY: the call reads nothing of its caller's.
    if READER.load(Ordering::SeqCst) == unsafe { libc::gettid() } {
        WAITS.store(true, Ordering::SeqCst);
    }
}

#[no_mangle]
unsafe extern "C" fn recvmsg(fd: c_int, message: *mut libc::msghdr, flags: c_int) -> isize {
    let got = libc::syscall(libc::SYS_recvmsg, fd, message, flags) as isize;
    let error = *libc::__errno_location();
    let mut peer = std::mem::MaybeUninit::<libc::sockaddr_storage>::uninit();
    let mut size = std::mem::size_of_val(&peer) as libc::socklen_t;
    if libc::getpeername(fd, peer.as_mut_ptr().cast(), &mut size) == 0 {
        if got < 0 {
            FOUND_NONE.fetch_add(1, Ordering::SeqCst);
        } else {
            WAITS.store(false, Ordering::SeqCst);
            READER.store(libc::gettid(), Ordering::SeqCst);
            TOOK.fetch_add(1, Ordering::SeqCst);
        }
    }
    *libc::__errno_location() = error;
    got
}

#[no_mangle]
unsafe extern "C" fn poll(on: *mut libc::pollfd, count: libc::nfds_t, timeout_ms: c_int) -> c_int {
    waits();
    let within = libc::timespec {
        tv_sec: (timeout_ms / 1000).into(),
        tv_nsec: (timeout_ms % 1000 * 1_000_000).into(),
    };
    let within = if timeout_ms < 0 {
        std::ptr::null()
    } else {
        std::ptr::from_ref(&within)
    };
    libc::ppoll(on, count, within, std::ptr::null())
}

#[no_mangle]
unsafe extern "C" fn epoll_wait(
    set: c_int,
    events: *mut libc::epoll_event,
    most: c_int,
    timeout_ms: c_int,
) -> c_int {
    waits();
    libc::epoll_pwait(set, events, most, timeout_ms, std::ptr::null())
}

/// Count a sample in the counter `context` is.
unsafe extern "C" fn on_sample(_: *const z_loaned_sample_t, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// The context is the test's, which outlives the subscriber.
unsafe extern "C" fn on_drop(_: *mut c_void) {}

/// A session in `mode` whose `key` names `at`, under the `policy` given.
unsafe fn open(mode: &CStr, key: u8, at: &str, policy: (&CStr, &CStr)) -> z_owned_session_t {
    let at = CString::new(at).expect("a locator holds no zero");
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    for (key, value) in [(Z_CONFIG_MODE_KEY, mode), (key, at.as_c_str())] {
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut config), key, value.as_ptr()),
            Z_OK
        );
    }
    let (name, value) = policy;
    assert_eq!(
        zext_config_set_policy(
            z_config_loan_mut(&mut config),
            name.as_ptr(),
            value.as_ptr()
        ),
        Z_OK,
        "{name:?} {value:?}"
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut config), std::ptr::null()),
        Z_OK,
        "{mode:?} {at:?}"
    );
    session
}

/// Put one sample of eight bytes on `key`, as one that waits for its link's room.
unsafe fn put(session: &z_owned_session_t, key: &z_view_keyexpr_t) {
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"12345678".as_ptr()),
        Z_OK
    );
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = 1;
    let put = z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(key),
        z_bytes_move(&mut payload),
        &options,
    );
    assert_eq!(put, Z_OK);
}

/// The receives a session in `mode` that dialled a `udp/` port makes for `LONE` samples, each put once
/// the reader of the one before it waits again: those that took a datagram, and those that found none.
/// The session's `concurrent-reads` policy is `concurrent`: on, its link is an owner's, off, its one
/// reader's.
fn receives(mode: &CStr, concurrent: &CStr) -> (usize, usize) {
    let heard = AtomicUsize::new(0);
    // SAFETY: fresh configs, sessions and a subscriber of this frame, all released before it returns;
    // the subscriber's context is `heard`, which outlives it.
    unsafe {
        let address = own_address();
        let mut listener = open(
            c"peer",
            Z_CONFIG_LISTEN_KEY,
            &format!("udp/{address}:0"),
            (c"listen-port-zero", c"on"),
        );
        let port = datagram_port_at(address);
        let mut dialler = open(
            mode,
            Z_CONFIG_CONNECT_KEY,
            &format!("udp/{address}:{port}"),
            (c"concurrent-reads", concurrent),
        );
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/lone".as_ptr()),
            Z_OK
        );
        let mut closure = std::mem::zeroed();
        let context = std::ptr::from_ref(&heard).cast_mut().cast();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), context),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&dialler),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        until("the listener to know the subscriber", || {
            put(&listener, &key);
            heard.load(Ordering::SeqCst) > 0
        });
        let rests = || until("the reader to wait again", || WAITS.load(Ordering::SeqCst));
        rests();
        let counts = || [&TOOK, &FOUND_NONE].map(|count| count.load(Ordering::SeqCst));
        let before = counts();
        for _ in 0..LONE {
            let had = heard.load(Ordering::SeqCst);
            put(&listener, &key);
            until("the sample", || heard.load(Ordering::SeqCst) > had);
            rests();
        }
        let after = counts();
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        z_session_drop(z_session_move(&mut dialler));
        z_session_drop(z_session_move(&mut listener));
        (after[0] - before[0], after[1] - before[1])
    }
}

/// The samples put one at a time.
const LONE: usize = 512;

/// The most of them behind which a reader asks the host for another. It doubles how many it passes over
/// after each time it found none, up to 127, so its looks at `LONE` are eleven, and one of another
/// datagram that comes meanwhile, a KeepAlive's, is one more at most.
const LOOKS: usize = 16;

/// A session that dialled a `udp/` port asks the host for a datagram once for each that comes alone,
/// and few times more, whoever its reader is: the one of a session of one reader, zenoh-pico's own
/// form, and the thread that owns the link's face. CONTROL: each sample came in a datagram of its own.
/// Turned red by a read task that says nothing of its next wait (`PassReading::waits_next`), whose link
/// asks the host once more behind each datagram.
#[test]
fn a_dialled_datagram_link_reads_once_for_each_lone_datagram() {
    let mut more = Vec::new();
    for mode in [c"client", c"peer"] {
        for concurrent in [c"off", c"on"] {
            let (took, none) = receives(mode, concurrent);
            assert!(
                took >= LONE,
                "CONTROL: {took} datagrams, {mode:?} {concurrent:?}"
            );
            if none > LOOKS {
                more.push(format!("{mode:?}, {concurrent:?}: {none} behind {took}"));
            }
        }
    }
    assert!(more.is_empty(), "receives that found none: {more:#?}");
}
