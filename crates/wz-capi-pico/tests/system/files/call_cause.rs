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
                (told.serial, told.result, told.kind, told.links_lost),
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
mod stand_ins {
    use std::ffi::CString;
    use std::net::{SocketAddr, TcpListener};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use wz_capi_pico::link_cause::{
        ZEXT_LINK_CAUSE_PEER_FULL, ZEXT_LINK_CAUSE_PEER_REFUSED, ZEXT_LINK_CAUSE_RESET,
    };
    use wz_capi_pico::result::Z_ERR_TRANSPORT_TX_FAILED;
    use wz_capi_pico::{
        z_bytes_copy_from_buf, z_bytes_move, z_config_default, z_config_loan_mut, z_config_move,
        z_open, z_owned_config_t, z_owned_session_t, z_put, z_put_options_default, z_put_options_t,
        z_session_drop, z_session_loan, z_session_move, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    };
    use wz_session_core::close_reason::CloseReason;
    use wz_session_core::link_restriction::LinkSlot;

    use super::super::teardown_after_the_peer::{answered, batch, opened, say, CLOSE};
    use super::*;

    /// pico's `Z_CONGESTION_CONTROL_BLOCK`.
    const CONGESTION_BLOCK: wz_capi_pico::qos::z_congestion_control_t = 1;

    /// The slot of the one endpoint a session here dials.
    fn dialled() -> u8 {
        LinkSlot::dial(0).expect("a build dials one endpoint").get()
    }

    /// The locator of `at`.
    fn locator(at: SocketAddr) -> CString {
        CString::new(format!("tcp/{at}")).expect("a locator holds no NUL")
    }

    /// A blocking put waits for the room of a link whose peer reads nothing, and the peer resets the
    /// link in that wait: the put says so, by the link's slot and the host's number, whichever of the
    /// session's threads met the reset, and whether a write or a read of the link met it. Turned red
    /// by a put that tells a loss its own write did not meet as one of a cause unknown.
    #[test]
    fn a_put_whose_link_is_reset_in_its_wait_for_room_tells_the_reset() {
        const VALUE: [u8; 40_000] = [0x5A; 40_000];
        const PUT_AT_MOST: usize = 10_000;
        /// How long the count of the puts rests before one of them is taken as waiting.
        const RESTS: Duration = Duration::from_millis(200);
        let _program = crate::programs::admit();
        let at = TcpListener::bind(("127.0.0.1", 0)).expect("a port of the loopback");
        let endpoint = locator(at.local_addr().expect("its address"));
        let (made, over) = (AtomicUsize::new(0), AtomicBool::new(false));
        std::thread::scope(|threads| {
            threads.spawn(|| {
                let stream = answered(&at);
                // What was not read as the socket closes is answered with a reset.
                let mut last = 0;
                loop {
                    std::thread::sleep(RESTS);
                    let now = made.load(Ordering::SeqCst);
                    if over.load(Ordering::SeqCst) || (now > 0 && now == last) {
                        break;
                    }
                    last = now;
                }
                drop(stream);
            });
            // SAFETY: each handle is made here and let go of once.
            unsafe {
                let mut session = opened(&endpoint);
                let mut view: z_view_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    z_view_keyexpr_from_str(&mut view, c"cause/reset".as_ptr()),
                    Z_OK
                );
                let before = record().serial;
                let refused = (0..PUT_AT_MOST)
                    .map(|_| {
                        made.fetch_add(1, Ordering::SeqCst);
                        let mut payload = core::mem::zeroed();
                        let copied =
                            z_bytes_copy_from_buf(&mut payload, VALUE.as_ptr(), VALUE.len());
                        assert_eq!(copied, Z_OK);
                        let mut options: z_put_options_t = core::mem::zeroed();
                        z_put_options_default(&mut options);
                        options.congestion_control = CONGESTION_BLOCK;
                        z_put(
                            z_session_loan(&session),
                            z_view_keyexpr_loan(&view),
                            z_bytes_move(&mut payload),
                            &options,
                        )
                    })
                    .find(|&code| code != Z_OK);
                let told = record();
                over.store(true, Ordering::SeqCst);
                assert_eq!(refused, Some(Z_ERR_TRANSPORT_TX_FAILED));
                assert_eq!(
                    (told.serial, told.kind, told.slot, told.links_lost),
                    (before + 1, ZEXT_LINK_CAUSE_RESET, dialled(), 1),
                    "the host's number, {}",
                    told.native
                );
                assert_eq!(
                    std::io::Error::from_raw_os_error(told.native).kind(),
                    std::io::ErrorKind::ConnectionReset
                );
                z_session_drop(z_session_move(&mut session));
            }
        });
    }

    /// An open whose peer closes each handshake says that the peer did, and for what, though the last
    /// dial of its time was cut before the peer answered it. Turned red by an open that tells the dial
    /// its own deadline cut.
    #[test]
    fn an_open_whose_peer_closes_its_handshakes_tells_the_peers_reason() {
        let _program = crate::programs::admit();
        for (reason, kind) in [
            (CloseReason::Generic, ZEXT_LINK_CAUSE_PEER_REFUSED),
            (CloseReason::Unsupported, ZEXT_LINK_CAUSE_PEER_REFUSED),
            (CloseReason::Invalid, ZEXT_LINK_CAUSE_PEER_REFUSED),
            (CloseReason::MaxSessions, ZEXT_LINK_CAUSE_PEER_FULL),
            (CloseReason::MaxLinks, ZEXT_LINK_CAUSE_PEER_FULL),
        ] {
            let at = TcpListener::bind(("127.0.0.1", 0)).expect("a port of the loopback");
            let endpoint = locator(at.local_addr().expect("its address"));
            let over = AtomicBool::new(false);
            let (code, told) = std::thread::scope(|threads| {
                threads.spawn(|| {
                    while let Ok((mut stream, _)) = at.accept() {
                        if over.load(Ordering::SeqCst) {
                            break;
                        }
                        let _syn = batch(&mut stream);
                        say(&mut stream, &[CLOSE, reason as u8]);
                    }
                });
                // SAFETY: owned values of zero bits are null, and the open takes the config.
                let answer = unsafe {
                    let mut config: z_owned_config_t = core::mem::zeroed();
                    assert_eq!(z_config_default(&mut config), Z_OK);
                    let of = z_config_loan_mut(&mut config);
                    assert_eq!(
                        zp_config_insert(of, Z_CONFIG_CONNECT_KEY, endpoint.as_ptr()),
                        Z_OK
                    );
                    let mut session: z_owned_session_t = core::mem::zeroed();
                    let code = z_open(&mut session, z_config_move(&mut config), null());
                    (code, record())
                };
                over.store(true, Ordering::SeqCst);
                // The stand-in's last wait ends with a dial of the test's own.
                let _ = std::net::TcpStream::connect(at.local_addr().expect("its address"));
                answer
            });
            assert_ne!(code, Z_OK, "{reason:?}");
            assert_eq!(
                (told.kind, told.native, told.slot),
                (kind, reason as i32, dialled()),
                "{reason:?}"
            );
        }
    }
}
