// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record each of the host's threads has of its last call that failed (`call-cause`).

use core::ptr::null;

use wz_capi_pico::call_cause::{zext_call_cause_t, zext_call_get_cause};
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_NULL, Z_OK};
use wz_capi_pico::session_endpoint::{zext_endpoint_facts_t, zext_session_get_endpoint};

/// What the calling thread's record holds.
fn record() -> zext_call_cause_t {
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
