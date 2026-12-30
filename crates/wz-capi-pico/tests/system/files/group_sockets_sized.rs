// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The buffers a group's locator states (`#so_rcvbuf=`, `#so_sndbuf=`), read back from the sockets the
//! system gave the session: whichever door of the C surface named the group. What one member sends in
//! a burst waits in the one joined socket of each other member, so a buffer that is not given is
//! datagrams lost with nothing said.

use std::ffi::{c_int, CStr, CString};

use wz_capi_pico::result::{Z_EINVAL, Z_OK};
use wz_capi_pico::session_groups::zext_config_group;
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY,
};

/// A door of the C surface that names a group.
#[derive(Clone, Copy, Debug)]
enum Door {
    /// The listen key of the config.
    ListenKey,
    /// A row of `zext_config_group`.
    GroupRow,
}

/// How many datagram sockets of this process hold `bytes` in the buffer `name`.
fn sockets_that_hold(name: c_int, bytes: c_int) -> usize {
    let open = std::fs::read_dir("/proc/self/fd").expect("the open descriptors");
    open.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<c_int>().ok())
        .filter(|fd| {
            let option = |name| {
                let mut value: c_int = 0;
                let mut len = size_of::<c_int>() as libc::socklen_t;
                // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size. A
                // descriptor that is no socket, or that was closed since, is an error answered.
                let rc = unsafe {
                    libc::getsockopt(
                        *fd,
                        libc::SOL_SOCKET,
                        name,
                        (&raw mut value).cast(),
                        &raw mut len,
                    )
                };
                (rc == 0).then_some(value)
            };
            option(libc::SO_TYPE) == Some(libc::SOCK_DGRAM) && option(name) == Some(bytes)
        })
        .count()
}

/// The session of a peer in the group `locator` names through `door`.
unsafe fn open_in(door: Door, locator: &CStr) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let loaned = z_config_loan_mut(&mut cfg);
    assert_eq!(
        zp_config_insert(loaned, Z_CONFIG_MODE_KEY, c"peer".as_ptr()),
        Z_OK
    );
    let named = match door {
        Door::ListenKey => zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, locator.as_ptr()),
        Door::GroupRow => {
            zext_config_group(loaned, std::ptr::null(), locator.as_ptr(), std::ptr::null())
        }
    };
    assert_eq!(named, Z_OK, "{door:?}");
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "{door:?}"
    );
    session
}

/// A session in a group whose locator states the buffers of its sockets holds one socket with the
/// receive buffer and one with the send buffer, whichever door named the group, and none once it is
/// closed. The CONTROL is the same group with no buffer stated, no socket of which holds either
/// size. A size that is no number is refused as the row is added. Turned red by a group whose reader
/// passes over the two keys (`group_locator::group_keys`), or whose link is laid without them
/// (`multicast::lay_link`).
#[test]
fn a_groups_sockets_hold_the_buffers_its_locator_states() {
    let _program = crate::programs::admit();
    const RECEIVES: c_int = 50_000;
    const SENDS: c_int = 30_000;
    // Linux doubles what it is asked for, for the records it charges, and says the double.
    let held = || {
        [(libc::SO_RCVBUF, RECEIVES), (libc::SO_SNDBUF, SENDS)]
            .map(|(name, asked)| sockets_that_hold(name, 2 * asked))
    };
    for door in [Door::ListenKey, Door::GroupRow] {
        for (config, each) in [
            (String::new(), 0),
            (format!(";so_rcvbuf={RECEIVES};so_sndbuf={SENDS}"), 1),
        ] {
            let locator = CString::new(format!("udp/239.255.77.73:7473#iface=lo{config}")).unwrap();
            // SAFETY: a fresh session of this test, closed and dropped once.
            unsafe {
                let mut session = open_in(door, &locator);
                assert_eq!(held(), [each; 2], "{door:?}: {locator:?}");
                z_close(z_session_loan_mut(&mut session), std::ptr::null());
                z_session_drop(z_session_move(&mut session));
            }
            assert_eq!(held(), [0; 2], "{door:?}: closed");
        }
    }
    // SAFETY: a fresh config, which the refused row leaves as it was.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let loaned = z_config_loan_mut(&mut cfg);
        let bad = c"udp/239.255.77.73:7473#iface=lo;so_rcvbuf=big";
        assert_eq!(
            zext_config_group(loaned, std::ptr::null(), bad.as_ptr(), std::ptr::null()),
            Z_EINVAL
        );
        wz_capi_pico::z_config_drop(z_config_move(&mut cfg));
    }
}
