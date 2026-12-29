// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! One session in two groups that share a port, over the host's own sockets as the library stacks
//! them, driven through the exported symbols: two groups on a device each, and one group on two
//! devices. Neither takes a capability of its own: the device a datagram came in on tells the two
//! apart. The links are the build's whole stack, so in a build with `dtls/` links the session asks
//! the groups' joiner through them.
//!
//! A session also joins two groups of one device on one port, by the address each datagram was sent
//! to; the CONTROL is one group on a device named by its name and by its address, which the
//! endpoints do not show to be one.

use std::collections::BTreeSet;
use std::ffi::{c_void, CStr};
use std::sync::Mutex;

use wz_capi_pico::result::ZEXT_ERR_GROUP_DESTINATION_UNKNOWN;
use wz_capi_pico::session_groups::{
    zext_config_group, zext_group_options_default, zext_group_options_t, ZEXT_GROUP_LOOPBACK_ON,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_congestion_control_t, z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_config_t,
    z_owned_session_t, z_owned_slice_t, z_owned_subscriber_t, z_put, z_put_options_default,
    z_put_options_t, z_sample_payload, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move,
    z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, ZResult, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_host_test_support::stall;

/// pico's `Z_CONGESTION_CONTROL_BLOCK`: a put that waits for the group's send place.
const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// The key every member puts on and the session of both groups subscribes to.
const KEY: &CStr = c"demo/groups-on-one-port";

/// The payloads a subscriber heard. It outlives the session it is lent to.
type Heard = Mutex<BTreeSet<Vec<u8>>>;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*context.cast_const().cast::<Heard>();
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(z_sample_payload(sample), &mut slice) == Z_OK {
        let loaned = z_slice_loan(&slice);
        let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
        if let (false, Ok(mut heard)) = (data.is_null(), heard.lock()) {
            heard.insert(std::slice::from_raw_parts(data, len).to_vec());
        }
        z_slice_drop(z_slice_move(&mut slice));
    }
}

/// A peer in the group of each of `groups`, whose sockets hand the host's other members what they
/// send, or what `z_open` answered when it refused.
unsafe fn open_in(groups: &[&CStr]) -> Result<z_owned_session_t, ZResult> {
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
    options.loopback = ZEXT_GROUP_LOOPBACK_ON;
    for group in groups {
        assert_eq!(
            zext_config_group(loaned, std::ptr::null(), group.as_ptr(), &options),
            Z_OK,
            "{group:?}"
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
        Z_OK => Ok(session),
        refused => Err(refused),
    }
}

/// Close `session` and let it go.
unsafe fn close(mut session: z_owned_session_t) {
    z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
}

/// A view of [`KEY`].
unsafe fn key() -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    view
}

/// Put `says` from `session` on [`KEY`], waiting for the group's send place.
unsafe fn put(session: &z_owned_session_t, says: &CStr) {
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, says.as_ptr()), Z_OK);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&key()),
            z_bytes_move(&mut payload),
            &options,
        ),
        Z_OK,
        "a put of {says:?}"
    );
}

/// One session opens in both `groups` and hears the member that is in each alone. The members put
/// until then: what one puts before the session took its Join goes to nobody.
unsafe fn a_session_of_both_hears_a_member_of_each(groups: [&CStr; 2]) {
    let heard = Heard::default();
    let both = match open_in(&groups) {
        Ok(session) => session,
        Err(refused) => panic!("the session of {groups:?} was refused with {refused}"),
    };
    let mut closure = std::mem::zeroed();
    let context = std::ptr::from_ref(&heard).cast_mut().cast();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), None, context),
        Z_OK
    );
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(&both),
            &mut subscriber,
            z_view_keyexpr_loan(&key()),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    let says = [c"from the first", c"from the second"];
    let alone = groups.map(|group| open_in(&[group]).expect("a member of one group opens"));
    stall::until("the session to hear the member of each group", || {
        let told = heard.lock().unwrap().len();
        if told == says.len() {
            return true;
        }
        for (member, says) in alone.iter().zip(says) {
            put(member, says);
        }
        false
    });
    assert_eq!(
        *heard.lock().unwrap(),
        says.map(|says| says.to_bytes().to_vec()).into()
    );
    for member in alone {
        close(member);
    }
    assert_eq!(
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
        Z_OK
    );
    close(both);
}

/// Two groups that share a port open in one session and each is heard: on a device each, one group
/// on two devices, and two groups of one device. The CONTROL is one group on a device named by its
/// name and by its address, refused by name. Turned red by links that answer for the ones they wrap that nothing
/// tells two groups apart (`SessionLinks::groups_apart` of `DtlsLinks`), which refuse all three.
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn two_groups_of_one_session_share_a_port() {
    let _program = crate::programs::admit();
    // The network is this child's own, so the port is nobody else's.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(two_groups_of_one_session_share_a_port),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let first = c"udp/239.255.77.71:7447#iface=lo";
    unsafe {
        for second in [
            c"udp/239.255.77.72:7447#iface=wzhost0",
            c"udp/239.255.77.71:7447#iface=wzhost0",
            c"udp/239.255.77.72:7447#iface=lo",
        ] {
            a_session_of_both_hears_a_member_of_each([first, second]);
        }
        assert_eq!(
            open_in(&[first, c"udp/239.255.77.71:7447#iface=127.0.0.1"]).err(),
            Some(ZEXT_ERR_GROUP_DESTINATION_UNKNOWN),
            "CONTROL: one group on one device, named two ways"
        );
    }
}
