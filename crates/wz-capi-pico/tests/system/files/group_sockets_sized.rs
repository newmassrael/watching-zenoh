// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a group states of its sockets: the buffers of its locator (`#so_rcvbuf=`, `#so_sndbuf=`), read
//! back from the sockets the system gave the session, and the loopback of its options, whichever door of the C surface named the group. What one member sends in
//! a burst waits in the one joined socket of each other member, so a buffer that is not given is
//! datagrams lost with nothing said.

use std::ffi::{c_int, CStr, CString};

use wz_capi_pico::result::{ZResult, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_OK};
use wz_capi_pico::session_groups::{
    zext_config_group, zext_group_options_default, zext_group_options_t, ZEXT_GROUP_LOOPBACK_OFF,
};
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

/// What `z_open` answers a peer in the group `locator` names through `door`, and its session.
unsafe fn open_of(door: Door, locator: &CStr) -> (ZResult, z_owned_session_t) {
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
    let opened = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    (opened, session)
}

/// The session of a peer in the group `locator` names through `door`, which opens.
unsafe fn open_in(door: Door, locator: &CStr) -> z_owned_session_t {
    let (opened, session) = open_of(door, locator);
    assert_eq!(opened, Z_OK, "{door:?}");
    session
}

/// What the system reports of the receive buffer of a datagram socket it was asked `bytes` of: a
/// Linux host doubles it, and holds it to its own maximum (`net.core.rmem_max`).
fn reported_of(bytes: c_int) -> c_int {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // SAFETY: a socket call that takes no pointer.
    let made = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    assert!(made >= 0, "a probe socket");
    // SAFETY: `made` is an open descriptor that nothing else owns.
    let probe = unsafe { OwnedFd::from_raw_fd(made) };
    let mut value = bytes;
    let mut len = size_of::<c_int>() as libc::socklen_t;
    // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
    let (set, got) = unsafe {
        (
            libc::setsockopt(
                probe.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&raw const value).cast(),
                len,
            ),
            libc::getsockopt(
                probe.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&raw mut value).cast(),
                &raw mut len,
            ),
        )
    };
    assert_eq!((set, got), (0, 0), "the probe socket");
    value
}

/// A session in a group whose locator states the buffers of its sockets holds a socket with the
/// receive buffer the system gives that size and one with the send buffer, whichever door named the
/// group, and none once it is closed. The CONTROL is the same group with no buffer stated, no socket
/// of which holds the send size: its receive buffer may be the same on a host that holds every socket
/// to its own maximum. A size that is no number is refused as the row is added. Turned red by a group whose reader
/// passes over the two keys (`group_locator::group_keys`), or whose link is laid without them
/// (`multicast::lay_link`).
#[test]
fn a_groups_sockets_hold_the_buffers_its_locator_states() {
    let _program = crate::programs::admit();
    // The least a group may state for its receive buffer, so that the system is asked for a size of
    // its own rather than the default of a group.
    const RECEIVES: c_int = 400_000;
    const SENDS: c_int = 30_000;
    let received = reported_of(RECEIVES);
    // Linux doubles what it is asked for, for the records it charges, and says the double.
    let sent = || sockets_that_hold(libc::SO_SNDBUF, 2 * SENDS);
    for door in [Door::ListenKey, Door::GroupRow] {
        for (config, each) in [
            (String::new(), 0),
            (format!(";so_rcvbuf={RECEIVES};so_sndbuf={SENDS}"), 1),
        ] {
            let locator = CString::new(format!("udp/239.255.77.73:7473#iface=lo{config}")).unwrap();
            // SAFETY: a fresh session of this test, closed and dropped once.
            unsafe {
                let mut session = open_in(door, &locator);
                assert_eq!(sent(), each, "{door:?}: {locator:?}");
                assert!(
                    each == 0 || sockets_that_hold(libc::SO_RCVBUF, received) >= 1,
                    "{door:?}: {locator:?}"
                );
                z_close(z_session_loan_mut(&mut session), std::ptr::null());
                z_session_drop(z_session_move(&mut session));
            }
            assert_eq!(sent(), 0, "{door:?}: closed");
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

/// A group whose locator states a receive buffer too small for what its members send in one burst is
/// refused, whichever door named it, with no socket kept; the CONTROL is the least a group may state,
/// which opens. Turned red by a size that is taken as stated.
#[test]
fn a_group_stating_a_receive_buffer_under_the_least_is_refused() {
    let _program = crate::programs::admit();
    for door in [Door::ListenKey, Door::GroupRow] {
        for (bytes, answered) in [(399_999, Z_ERR_CONFIG_INVALID_VALUE), (400_000, Z_OK)] {
            let locator =
                CString::new(format!("udp/239.255.77.74:7474#iface=lo;so_rcvbuf={bytes}")).unwrap();
            // SAFETY: a fresh session of this test, closed and dropped once where it opened.
            unsafe {
                let (opened, mut session) = open_of(door, &locator);
                assert_eq!(opened, answered, "{door:?}: {locator:?}");
                if opened == Z_OK {
                    z_close(z_session_loan_mut(&mut session), std::ptr::null());
                    z_session_drop(z_session_move(&mut session));
                }
            }
        }
    }
}

/// A group whose options state loopback off opens. This file's tests run on a Linux host, where off
/// is the sender's choice; a host where it is the receiver's is stood in for by the link's own test
/// (`wz-runtime-posix`'s `a_link_under_loopback_off_is_laid_where_the_option_is_the_receivers`).
/// Turned red by a row's off refused on every host.
#[test]
fn a_group_stating_loopback_off_opens() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config and session of this test, each moved or dropped once.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let loaned = z_config_loan_mut(&mut cfg);
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_MODE_KEY, c"peer".as_ptr()),
            Z_OK
        );
        let mut options: zext_group_options_t = std::mem::zeroed();
        options.struct_size = size_of::<zext_group_options_t>();
        zext_group_options_default(&mut options);
        options.loopback = ZEXT_GROUP_LOOPBACK_OFF;
        let locator = c"udp/239.255.77.75:7476#iface=lo";
        assert_eq!(
            zext_config_group(loaned, std::ptr::null(), locator.as_ptr(), &options),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}
