// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record each of the host's threads has of its last call that failed (`call-cause`).

use core::ptr::null;

use wz_capi_pico::call_cause::{zext_call_cause_t, zext_call_get_cause};
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_NULL, Z_OK};
use wz_capi_pico::session_endpoint::{zext_endpoint_facts_t, zext_session_get_endpoint};

/// What the calling thread's record holds.
pub(super) fn record() -> zext_call_cause_t {
    // SAFETY: every field is an integer, for which zero is a value.
    let mut out: zext_call_cause_t = unsafe { core::mem::zeroed() };
    out.struct_size = size_of::<zext_call_cause_t>();
    // SAFETY: `out` is this function's and of the size it states.
    assert_eq!(unsafe { zext_call_get_cause(&mut out) }, Z_OK);
    out
}

/// The calling thread's last failure: how many of its calls failed, and what the last answered.
fn last() -> (u32, i8) {
    let out = record();
    (out.serial, out.result)
}

/// A call that fails before it reads a session: for its NULL session, or for a struct that states
/// `size` bytes, too few.
fn fail(size: usize) -> i8 {
    // SAFETY: as in `last`, and `false` is zero.
    let mut out: zext_endpoint_facts_t = unsafe { core::mem::zeroed() };
    out.struct_size = size;
    // SAFETY: a NULL session is refused, and `out` is this function's.
    unsafe { zext_session_get_endpoint(null(), 0, &mut out) }
}

/// A thread reads the failure of its own last call and none of another thread's, which reads none
/// until a call of its own fails. Turned red by a record two threads share.
#[test]
fn a_thread_reads_its_own_failure_alone() {
    let _program = crate::programs::admit();
    let before = last().0;
    assert_eq!(fail(size_of::<zext_endpoint_facts_t>()), Z_ERR_NULL);
    let own = (before + 1, Z_ERR_NULL);
    assert_eq!(last(), own);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            assert_eq!(last(), (0, 0), "a new thread failed nothing");
            assert_eq!(fail(0), Z_EINVAL);
            assert_eq!(last(), (1, Z_EINVAL));
        });
    });
    assert_eq!(last(), own);
}

/// Opens refused by the loopback of the host.
#[cfg(feature = "link-tcp")]
mod refused_opens {
    use std::ffi::CString;
    use std::net::TcpListener;

    use wz_capi_pico::link_cause::{ZEXT_LINK_CAUSE_NO_SOCKET, ZEXT_LINK_CAUSE_REFUSED};
    use wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED;
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
        z_owned_session_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    };
    use wz_host_test_support::kept_port::KeptPort;
    use wz_session_core::link_restriction::LinkSlot;

    use super::*;

    /// What an open whose config states the loopback's `port` at `key` answers. None here opens.
    fn open(key: u8, port: u16) -> i8 {
        let locator =
            CString::new(format!("tcp/127.0.0.1:{port}")).expect("a locator holds no NUL");
        // SAFETY: owned values of zero bits are null; every pointer is to a value of this frame, and
        // the open takes the config.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            let stated = zp_config_insert(z_config_loan_mut(&mut config), key, locator.as_ptr());
            assert_eq!(stated, Z_OK);
            let mut session: z_owned_session_t = core::mem::zeroed();
            z_open(&mut session, z_config_move(&mut config), null())
        }
    }

    /// An open that comes to no session tells which endpoint did not come to a link, why, and the
    /// host's own number: a dial nobody listens for, and a port another socket holds. Turned red by a
    /// refused open answered by its code alone (`open_refusal_why`).
    #[test]
    fn a_refused_open_tells_why_its_endpoint_came_to_no_link() {
        let _program = crate::programs::admit();
        let quiet = KeptPort::take();
        let held = TcpListener::bind("127.0.0.1:0").expect("a port of the loopback");
        let taken = held.local_addr().expect("its address").port();
        for (key, port, kind, number, slot) in [
            (
                Z_CONFIG_CONNECT_KEY,
                quiet.port(),
                ZEXT_LINK_CAUSE_REFUSED,
                std::io::ErrorKind::ConnectionRefused,
                LinkSlot::dial(0),
            ),
            (
                Z_CONFIG_LISTEN_KEY,
                taken,
                ZEXT_LINK_CAUSE_NO_SOCKET,
                std::io::ErrorKind::AddrInUse,
                LinkSlot::listener(0),
            ),
        ] {
            let before = record().serial;
            assert_eq!(open(key, port), Z_ERR_TRANSPORT_OPEN_FAILED);
            let told = record();
            assert_eq!(
                (told.serial, told.result, told.kind, told.links_failed),
                (before + 1, Z_ERR_TRANSPORT_OPEN_FAILED, kind, 0)
            );
            assert_eq!(
                std::io::Error::from_raw_os_error(told.native).kind(),
                number,
                "the host's number, {}",
                told.native
            );
            let slot = slot.expect("a build has a first slot of each");
            assert_eq!(told.slot, slot.get());
        }
    }
}

/// Sessions whose far end is a stand-in of the test's on the loopback of the host.
#[cfg(feature = "link-tcp")]
pub(super) mod stand_ins {
    use std::ffi::{CStr, CString};
    use std::io::ErrorKind;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use wz_capi_pico::link_cause::{
        ZEXT_LINK_CAUSE_PEER_FULL, ZEXT_LINK_CAUSE_PEER_REFUSED, ZEXT_LINK_CAUSE_RESET,
    };
    use wz_capi_pico::result::Z_ERR_TRANSPORT_TX_FAILED;
    use wz_capi_pico::{
        z_bytes_copy_from_buf, z_bytes_move, z_config_default, z_config_loan_mut, z_config_move,
        z_open, z_owned_config_t, z_owned_session_t, z_put, z_put_options_default, z_put_options_t,
        z_session_drop, z_session_loan, z_session_move, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
        Z_CONFIG_CONNECT_TIMEOUT_KEY, Z_CONFIG_MODE_KEY,
    };
    use wz_host_test_support::stall::until;
    use wz_session_core::close_reason::CloseReason;
    use wz_session_core::link_restriction::LinkSlot;

    use super::super::teardown_after_the_peer::{answered, batch, say, CLOSE};
    use super::*;

    /// pico's `Z_CONGESTION_CONTROL_BLOCK`.
    const CONGESTION_BLOCK: wz_capi_pico::qos::z_congestion_control_t = 1;

    /// The slot of the one endpoint a session here dials.
    fn dialled() -> u8 {
        LinkSlot::dial(0).expect("a build dials one endpoint").get()
    }

    /// The modes a session here is opened in: a client's transport is its one link, a peer's stands
    /// without it.
    pub(in super::super) const MODES: &[&CStr] = &[
        c"client",
        #[cfg(feature = "peer")]
        c"peer",
    ];

    /// The locator of `at`.
    fn locator(at: &TcpListener) -> String {
        format!("tcp/{}", at.local_addr().expect("its address"))
    }

    /// What the open of a session of `mode` that dials `locator` again and again for `within`
    /// milliseconds, or once where it states none, answers, and the session.
    pub(in super::super) fn open(
        mode: &CStr,
        locator: &str,
        within: Option<&CStr>,
    ) -> (i8, z_owned_session_t) {
        let locator = CString::new(locator).expect("a locator holds no NUL");
        // SAFETY: owned values of zero bits are null; every pointer is to a value of this frame, and
        // the open takes the config.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            let within = within.map(|within| (Z_CONFIG_CONNECT_TIMEOUT_KEY, within));
            let stated = [
                (Z_CONFIG_MODE_KEY, mode),
                (Z_CONFIG_CONNECT_KEY, locator.as_c_str()),
            ];
            for (key, value) in stated.into_iter().chain(within) {
                let stated = zp_config_insert(z_config_loan_mut(&mut config), key, value.as_ptr());
                assert_eq!(stated, Z_OK);
            }
            let mut session: z_owned_session_t = core::mem::zeroed();
            let code = z_open(&mut session, z_config_move(&mut config), null());
            (code, session)
        }
    }

    /// What a blocking put of `len` bytes on `session` answers.
    ///
    /// # Safety
    /// `session` is a live session.
    unsafe fn put(session: &z_owned_session_t, len: usize) -> i8 {
        let value = vec![0x5A; len];
        let mut view: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut view, c"cause/reset".as_ptr()),
            Z_OK
        );
        let mut payload = core::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut payload, value.as_ptr(), len),
            Z_OK
        );
        let mut options: z_put_options_t = core::mem::zeroed();
        z_put_options_default(&mut options);
        options.congestion_control = CONGESTION_BLOCK;
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&view),
            z_bytes_move(&mut payload),
            &options,
        )
    }

    /// A blocking put waits for the room of a link whose peer reads nothing, and the peer resets the
    /// link in that wait: the put says so, by the link's slot and the host's number, whichever of the
    /// session's threads met the reset, and whether a write or a read of the link met it: a host tells
    /// the reset to the first that asks, and a write behind that one finds the pipe broken. Turned red
    /// by a put that tells a loss its own write did not meet as one of a cause unknown.
    #[test]
    fn a_put_whose_link_is_reset_in_its_wait_for_room_tells_the_reset() {
        let _program = crate::programs::admit();
        const PUT_AT_MOST: usize = 100_000;
        /// The looks the count of the puts rests before one of them is taken as waiting. One taken so
        /// too soon meets the reset in its own write and is told the same.
        const RESTS: usize = 200;
        let told_in = |mode: &CStr, len: usize| {
            let at = TcpListener::bind(("127.0.0.1", 0)).expect("a port of the loopback");
            let (made, over) = (AtomicUsize::new(0), AtomicBool::new(false));
            std::thread::scope(|threads| {
                threads.spawn(|| {
                    let stream = answered(&at);
                    // A socket closed with nothing unread ends its stream in order, so the first of
                    // the session's bytes past its handshake is waited for: it stays unread.
                    let unread = stream.peek(&mut [0]);
                    assert_eq!(unread.ok(), Some(1), "CONTROL: the session sends");
                    let (mut last, mut rested) = (0, 0);
                    until("a put to wait for room", || {
                        let now = made.load(Ordering::SeqCst);
                        rested = if now == last { rested + 1 } else { 0 };
                        last = now;
                        over.load(Ordering::SeqCst) || (now > 0 && rested == RESTS)
                    });
                    // What was not read as the socket closes is answered with a reset.
                    drop(stream);
                });
                let (code, mut session) = open(mode, &locator(&at), None);
                assert_eq!(code, Z_OK, "the session of a {mode:?} opens");
                let before = record().serial;
                let refused = (0..PUT_AT_MOST)
                    .map(|_| {
                        made.fetch_add(1, Ordering::SeqCst);
                        // SAFETY: the session is this scope's.
                        unsafe { put(&session, len) }
                    })
                    .find(|&code| code != Z_OK);
                let told = record();
                over.store(true, Ordering::SeqCst);
                // SAFETY: the session is let go of once.
                unsafe { z_session_drop(z_session_move(&mut session)) };
                let host = std::io::Error::from_raw_os_error(told.native).kind();
                let host = matches!(host, ErrorKind::ConnectionReset | ErrorKind::BrokenPipe);
                (
                    refused,
                    told.serial.wrapping_sub(before),
                    (told.kind, told.slot, told.links_failed),
                    host,
                )
            })
        };
        let reset = (
            Some(Z_ERR_TRANSPORT_TX_FAILED),
            1,
            (ZEXT_LINK_CAUSE_RESET, dialled(), 1),
            true,
        );
        let rows: Vec<_> = MODES
            .iter()
            .flat_map(|&mode| [(mode, 1_000), (mode, 40_000)])
            .collect();
        let told: Vec<_> = (rows.iter())
            .map(|&(mode, len)| ((mode, len), told_in(mode, len)))
            .collect();
        let right: Vec<_> = rows.iter().map(|&row| (row, reset)).collect();
        assert_eq!(told, right);
    }

    /// An open whose peer closes its handshake says that the peer did, and for what: one that dials
    /// once, and one that dials again until its time is out, whose last dial its own deadline cuts as
    /// the peer leaves it unanswered. Turned red by an open that tells the dial
    /// its own deadline cut.
    #[test]
    fn an_open_whose_peer_closes_its_handshakes_tells_the_peers_reason() {
        let _program = crate::programs::admit();
        let told_of = |mode: &CStr, reason: CloseReason, within: Option<&CStr>| {
            let at = TcpListener::bind(("127.0.0.1", 0)).expect("a port of the loopback");
            let over = AtomicBool::new(false);
            std::thread::scope(|threads| {
                threads.spawn(|| {
                    let mut unanswered = Vec::new();
                    for nth in 0.. {
                        let (mut stream, _) = at.accept().expect("a dial");
                        if over.load(Ordering::SeqCst) {
                            break;
                        }
                        let _syn = batch(&mut stream);
                        if nth == 0 {
                            say(&mut stream, &[CLOSE, reason as u8]);
                        }
                        unanswered.push(stream);
                    }
                });
                let (code, _refused) = open(mode, &locator(&at), within);
                let told = record();
                over.store(true, Ordering::SeqCst);
                // The stand-in's last wait ends with a dial of the test's own.
                let _ = std::net::TcpStream::connect(at.local_addr().expect("its address"));
                assert_ne!(code, Z_OK, "{mode:?} {reason:?}");
                (told.kind, told.native, told.slot)
            })
        };
        let rows: Vec<_> = MODES
            .iter()
            .flat_map(|&mode| {
                [
                    (mode, CloseReason::Generic, ZEXT_LINK_CAUSE_PEER_REFUSED),
                    (mode, CloseReason::Unsupported, ZEXT_LINK_CAUSE_PEER_REFUSED),
                    (mode, CloseReason::Invalid, ZEXT_LINK_CAUSE_PEER_REFUSED),
                    (mode, CloseReason::MaxSessions, ZEXT_LINK_CAUSE_PEER_FULL),
                    (mode, CloseReason::MaxLinks, ZEXT_LINK_CAUSE_PEER_FULL),
                ]
            })
            .flat_map(|row| [(row, None), (row, Some(c"1500"))])
            .collect();
        let told: Vec<_> = (rows.iter())
            .map(|&((mode, reason, _), within)| {
                (mode, reason, within, told_of(mode, reason, within))
            })
            .collect();
        let right: Vec<_> = (rows.iter())
            .map(|&((mode, reason, kind), within)| {
                (mode, reason, within, (kind, reason as i32, dialled()))
            })
            .collect();
        assert_eq!(told, right);
    }

    /// An open of a peer that listens and is told to fail on its endpoints answers partial
    /// connectivity, and says which endpoint came to no link and why: its one endpoint, one dialled
    /// besides the endpoint whose link came up, and one the walk passed before that endpoint. Turned
    /// red by a partial connectivity answered by its code alone (`open_refusal_why`).
    #[cfg(feature = "peer")]
    #[test]
    fn an_open_partly_connected_tells_the_endpoint_that_came_to_no_link() {
        use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_REFUSED;
        use wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;
        use wz_capi_pico::{Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_LISTEN_KEY};
        use wz_host_test_support::kept_port::KeptPort;
        let _program = crate::programs::admit();
        // What the open says where the endpoint in row `up` is the one that answers.
        let told_of = |dials: usize, up: Option<usize>| {
            let (quiet, own) = (KeptPort::take(), KeptPort::take());
            let listens = CString::new(format!("tcp/127.0.0.1:{}", own.port()));
            let listens = listens.expect("a locator holds no NUL");
            let at = TcpListener::bind(("127.0.0.1", 0)).expect("a port of the loopback");
            let dials: Vec<_> = (0..dials)
                .map(|row| match up {
                    Some(up) if up == row => locator(&at),
                    _ => format!("tcp/127.0.0.1:{}", quiet.port()),
                })
                .map(|dial| CString::new(dial).expect("a locator holds no NUL"))
                .collect();
            // Not joined: a dial that never comes would leave it waiting for one. It ends its side as
            // the session does, which a close may wait for.
            if up.is_some() {
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut answered(&at), &mut std::io::sink());
                });
            }
            let before = record().serial;
            // SAFETY: owned values of zero bits are null; every pointer is to a value of this
            // frame, and the open takes the config.
            let code = unsafe {
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(z_config_default(&mut config), Z_OK);
                let stated = [
                    (Z_CONFIG_MODE_KEY, c"peer"),
                    (Z_CONFIG_LISTEN_KEY, listens.as_c_str()),
                    (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, c"true"),
                ];
                // The locator stated last is the session's first row, as zenoh-pico walks them.
                let dials = dials.iter().rev();
                let dials = dials.map(|at| (Z_CONFIG_CONNECT_KEY, at.as_c_str()));
                for (key, value) in stated.into_iter().chain(dials) {
                    let config = z_config_loan_mut(&mut config);
                    assert_eq!(zp_config_insert(config, key, value.as_ptr()), Z_OK);
                }
                let mut session: z_owned_session_t = core::mem::zeroed();
                z_open(&mut session, z_config_move(&mut config), null())
            };
            let told = record();
            let number = std::io::Error::from_raw_os_error(told.native).kind();
            (
                (code, told.result, told.serial.wrapping_sub(before)),
                (told.kind, told.slot, told.links_failed),
                number,
            )
        };
        let rows = [(1, None, 0), (2, Some(0), 1), (2, Some(1), 0)];
        let told = rows.map(|(dials, up, _)| ((dials, up), told_of(dials, up)));
        let right = rows.map(|(dials, up, failed)| {
            let partial = Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;
            let slot = LinkSlot::dial(failed).expect("a build dials two endpoints");
            let refused = (ZEXT_LINK_CAUSE_REFUSED, slot.get(), 0);
            let number = ErrorKind::ConnectionRefused;
            ((dials, up), ((partial, partial, 1), refused, number))
        });
        assert_eq!(told, right);
    }
}
