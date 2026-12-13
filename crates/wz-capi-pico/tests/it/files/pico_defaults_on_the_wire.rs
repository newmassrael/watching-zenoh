// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer sees of the library's defaults, where they are zenoh-pico's and not zenoh's: a
//! session whose program states no policy.
//!
//! - A connection whose handshake fails is closed with nothing written on it, as zenoh-pico's
//!   accept task closes it (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
//!   `_Z_INFO("Connection accept handshake failed with error %d", ret);`), where zenoh writes a
//!   Close that says why (the policy `establishment-failure`).
//! - A group to listen on that names no interface is refused, as zenoh-pico's listen has no link
//!   for it (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `if (iface == NULL) {`), where zenoh
//!   joins it (the policy `multicast-link-requires-iface`).
//!
//! ```text
//! cargo test -p wz-capi-pico --features object-pool --test wz_capi_pico_it files::pico_defaults_on_the_wire::
//! ```
#![cfg(feature = "link-tcp")]
#![cfg(all(feature = "os-host", feature = "peer", feature = "multi-thread"))]

use std::ffi::{CStr, CString};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    ZResult, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// How long the refused peer waits for what the listener does: past the time a Close is given
/// before its link is let go of.
const READ_WITHIN: Duration = Duration::from_secs(5);

/// A peer that listens on `endpoint` and states nothing else, or what its open answered.
fn listen(endpoint: &CStr) -> Result<z_owned_session_t, ZResult> {
    // SAFETY: the config is made here and moved into the open, which fills the session it answers
    // `Z_OK` for.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in [
            (Z_CONFIG_MODE_KEY, c"peer"),
            (Z_CONFIG_LISTEN_KEY, endpoint),
        ] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut cfg), key, value.as_ptr()),
                Z_OK
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
            Z_OK => Ok(session),
            refused => Err(refused),
        }
    }
}

/// A bare client sends an OpenSyn where the listener awaits an InitSyn, and reads what the listener
/// writes until it lets go of the connection: nothing. Turned red by a listener whose sessions open
/// at zenoh's value, which writes a Close with the reason INVALID first.
#[test]
fn a_connection_whose_handshake_fails_is_closed_with_nothing_written_on_it() {
    /// An OpenSyn of a cookie one byte long, behind the two bytes a stream gives its length.
    const OPEN_SYN: [u8; 7] = [5, 0, 0x02, 0x0a, 0x00, 0x01, 0x5a];
    let _program = crate::programs::admit();
    let port = free_port();
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut listener =
        listen(&endpoint).unwrap_or_else(|rc| panic!("the listener opens on {endpoint:?}: {rc}"));

    let mut refused = TcpStream::connect(("127.0.0.1", port)).expect("the port takes a connection");
    refused
        .set_read_timeout(Some(READ_WITHIN))
        .expect("a read timeout");
    refused.write_all(&OPEN_SYN).expect("the link stands");
    let mut told = Vec::new();
    match refused.read_to_end(&mut told) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
        Err(e) => panic!("the listener let the connection stand: {e}, having written {told:?}"),
    }
    assert_eq!(told, [], "what the refused peer was told");

    // SAFETY: the session is open, closed and let go of once, here.
    unsafe {
        let _ = z_close(z_session_loan_mut(&mut listener), std::ptr::null());
        z_session_drop(z_session_move(&mut listener));
    }
}

/// A session told to listen on a group whose locator names no interface is refused with the code
/// zenoh-pico's listen answers a locator it has no link for. Turned red by a library whose sessions
/// open at zenoh's value, which joins the group on an interface of the host's.
#[cfg(feature = "multicast-transport")]
#[test]
fn a_group_to_listen_on_that_names_no_interface_is_no_link() {
    let _program = crate::programs::admit();
    let endpoint = CString::new(format!("udp/224.0.0.224:{}", free_port())).unwrap();
    match listen(&endpoint) {
        Err(rc) => assert_eq!(
            rc,
            wz_capi_pico::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
        ),
        Ok(_) => panic!("the session joined {endpoint:?}"),
    }
}
