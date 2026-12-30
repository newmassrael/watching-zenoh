// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What `z_scout` answers where the device its locator names cannot be asked by: absent, down, or
//! in a process the host gives no descriptor. The locator reads, so it is a link that did not open,
//! which a program may try again, and not a locator that is wrong. And what device `#iface=auto`
//! leaves it to.

use std::ffi::CStr;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, UdpSocket};
use std::process::Command;

use wz_capi_pico::result::{Z_ERR_SCOUT_NO_RESULTS, Z_ERR_TRANSPORT_OPEN_FAILED};
use wz_capi_pico::scout::{
    z_closure_hello, z_closure_hello_move, z_loaned_hello_t, z_owned_closure_hello_t, z_scout,
    z_scout_options_default, z_scout_options_t, Z_CONFIG_MULTICAST_LOCATOR_KEY,
    Z_CONFIG_SCOUTING_TIMEOUT_KEY,
};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, zp_config_insert, ZResult, Z_OK,
};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_host_test_support::stall::until;

/// A scout by the device of the network the test enters.
const NAMED: &CStr = c"udp/224.0.0.224:7446#iface=wzhost0";
/// One by whatever device the host has.
const UNNAMED: &CStr = c"udp/224.0.0.224:7446";

/// The kinds of the header a refusal here is told by, as numbers a build without the causes has.
const UNREACHABLE: u8 = 4;
const NO_SOCKET: u8 = 17;

unsafe extern "C" fn on_hello(_hello: *mut z_loaned_hello_t, _context: *mut core::ffi::c_void) {}

/// A config that scouts a millisecond on `locator`.
fn scouting(locator: &CStr) -> z_owned_config_t {
    // SAFETY: an owned value of zero bits is null; every pointer is to a value of this frame or a
    // text of the caller's.
    unsafe {
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, text) in [
            (Z_CONFIG_MULTICAST_LOCATOR_KEY, locator),
            (Z_CONFIG_SCOUTING_TIMEOUT_KEY, c"1"),
        ] {
            let stated = zp_config_insert(z_config_loan_mut(&mut config), key, text.as_ptr());
            assert_eq!(stated, Z_OK, "{text:?}");
        }
        config
    }
}

/// What a scout of a millisecond on `locator` answers.
fn scout(locator: &CStr) -> ZResult {
    let mut config = scouting(locator);
    // SAFETY: owned values of zero bits are null; every pointer is to a value of this frame, and
    // the scout takes the config and the closure.
    unsafe {
        let mut closure: z_owned_closure_hello_t = core::mem::zeroed();
        let made = z_closure_hello(&mut closure, Some(on_hello), None, core::ptr::null_mut());
        assert_eq!(made, Z_OK);
        let mut options: z_scout_options_t = core::mem::zeroed();
        z_scout_options_default(&mut options);
        options.timeout_ms = 1;
        z_scout(
            z_config_move(&mut config),
            z_closure_hello_move(&mut closure),
            &options,
        )
    }
}

/// Assert that a scout on `locator` is refused as a link that did not open, for the cause
/// `_why`: its kind and the host's number.
#[track_caller]
fn refused(locator: &CStr, _why: (u8, i32)) {
    assert_eq!(scout(locator), Z_ERR_TRANSPORT_OPEN_FAILED, "{locator:?}");
    #[cfg(feature = "call-cause")]
    {
        let told = super::call_cause::record();
        assert_eq!((told.kind, told.native), _why, "{locator:?}");
    }
}

/// Run `scouts` in a process the host gives no new descriptor.
fn with_no_descriptor(scouts: impl FnOnce()) {
    // SAFETY: an `rlimit` is two integers, for which zero is a value.
    let mut files: libc::rlimit = unsafe { core::mem::zeroed() };
    // SAFETY: the call writes a struct of this frame.
    let read = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut files) };
    assert_eq!(read, 0);
    let none = libc::rlimit {
        rlim_cur: 0,
        ..files
    };
    // SAFETY: the call reads a struct of this frame.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &none) }, 0);
    scouts();
    // SAFETY: as above.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &files) }, 0);
}

/// A scout by a device that is up asks (the CONTROL); by one the host has not, or has down, it is
/// refused as unreachable, and in a process with no descriptor left as given no socket, with the
/// host's number, whether or not its locator names the device. Turned red by a scout that answers
/// the code of a locator that is wrong, or that tells no cause.
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_scout_by_a_device_that_cannot_be_asked_by_is_no_wrong_locator() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_scout_by_a_device_that_cannot_be_asked_by_is_no_wrong_locator),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    assert_eq!(scout(NAMED), Z_OK, "CONTROL: the device is up");
    refused(c"udp/224.0.0.224:7446#iface=wz-none", (UNREACHABLE, 0));
    with_no_descriptor(|| {
        refused(NAMED, (NO_SOCKET, libc::EMFILE));
        refused(UNNAMED, (NO_SOCKET, libc::EMFILE));
    });
    assert_eq!(scout(NAMED), Z_OK, "CONTROL: a descriptor again");
    let down = Command::new("ip")
        .args(["link", "set", "wzhost0", "down"])
        .status()
        .expect("run ip");
    assert!(down.success());
    refused(NAMED, (UNREACHABLE, 0));
}

/// `#iface=auto` leaves a scout's device to the host, the one a group of that text is joined on: the
/// Scout of a `z_scout`, and of an open that looks its node up, is heard on the device the network
/// has. With the device down there is none to leave it to, and it is refused as by one that is
/// down. A library without `group-interface-auto` has the word name a device, which the network has
/// not, and refuses it so with the device up. Turned red by a word read as a device's name alone,
/// which asks nobody, or by one left to the host in the library without the switch.
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_scout_leaves_its_device_to_the_host_where_its_locator_says_auto() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_scout_leaves_its_device_to_the_host_where_its_locator_says_auto),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    const AUTO: &CStr = c"udp/224.0.0.224:7446#iface=auto";
    if !cfg!(feature = "group-interface-auto") {
        assert_eq!(scout(NAMED), Z_OK, "CONTROL: the device is up");
        refused(AUTO, (UNREACHABLE, 0));
        return;
    }
    let node = UdpSocket::bind("224.0.0.224:7446").expect("bind the group's address");
    node.join_multicast_v4(
        &Ipv4Addr::new(224, 0, 0, 224),
        &Ipv4Addr::new(10, 250, 255, 1),
    )
    .expect("join on the network's device");
    node.set_nonblocking(true).expect("a look that waits not");
    let heard = |by: &str| {
        let mut datagram = [0u8; 64];
        let (_, from) = until(format_args!("the Scout of {by}"), || {
            match node.recv_from(&mut datagram) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => None,
                came => Some(came.unwrap_or_else(|error| panic!("the Scout of {by}: {error}"))),
            }
        });
        assert_eq!(from.ip(), Ipv4Addr::new(10, 250, 255, 1), "{by}");
    };
    assert_eq!(scout(AUTO), Z_OK);
    heard("a scout");
    let mut config = scouting(AUTO);
    // SAFETY: an owned value of zero bits is null, and the open takes the config.
    let opened = unsafe {
        let mut session: z_owned_session_t = core::mem::zeroed();
        z_open(&mut session, z_config_move(&mut config), core::ptr::null())
    };
    assert_eq!(opened, Z_ERR_SCOUT_NO_RESULTS, "nobody answers");
    heard("an open's look");
    let down = Command::new("ip")
        .args(["link", "set", "wzhost0", "down"])
        .status()
        .expect("run ip");
    assert!(down.success());
    refused(AUTO, (UNREACHABLE, 0));
}
