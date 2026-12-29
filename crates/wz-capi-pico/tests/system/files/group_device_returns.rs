// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A member of a group whose endpoint names a network device, over the host's own sockets and
//! driven through the exported symbols, while that device goes and comes back holding another
//! address, keeps its name and loses its address for another, or hands its name to another device,
//! gone itself or there still:
//! the member is in the group by what the name holds now, as zenoh-pico's is, which reads the
//! device's address again each time it opens the group
//! (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
//! `unsigned long addrlen = __get_ip_from_iface(iface, rep._iptcp->ai_family, &lsockaddr);`).
//!
//! Two sessions of one process are the group: what one puts the host hands the other, both on the
//! device the endpoint names.

use std::collections::BTreeSet;
use std::ffi::{c_void, CStr};
use std::process::Command;
use std::sync::Mutex;

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_session_t,
    z_owned_slice_t, z_owned_subscriber_t, z_put, z_sample_payload, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan,
    z_slice_move, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, ZResult, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_host_test_support::stall;

/// The key the member puts on and the other subscribes to.
const KEY: &CStr = c"demo/group-device-returns";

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

/// Run `ip` with `line`'s words in the network the test entered.
fn ip(line: &str) {
    let done = Command::new("ip")
        .args(line.split_whitespace())
        .output()
        .expect("run ip");
    assert!(
        done.status.success(),
        "ip {line}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

/// Make the device `name` that carries multicast and holds `addresses`.
fn device(name: &str, addresses: &[&str]) {
    ip(&format!("link add {name} type dummy"));
    // No address but the test's own.
    ip(&format!("link set {name} addrgenmode none"));
    ip(&format!("link set {name} multicast on"));
    for address in addresses {
        hold(name, address);
    }
    ip(&format!("link set {name} up"));
}

/// Give the device `name` `address`, usable at once.
fn hold(name: &str, address: &str) {
    let no_wait = if address.contains(':') { " nodad" } else { "" };
    ip(&format!("addr add {address} dev {name}{no_wait}"));
}

/// A view of [`KEY`].
unsafe fn key() -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    view
}

/// A peer in the group `endpoint` names, and what it hears on [`KEY`].
struct Member {
    session: z_owned_session_t,
    subscriber: z_owned_subscriber_t,
    heard: Box<Heard>,
}

impl Member {
    fn of(endpoint: &CStr) -> Self {
        // SAFETY: every value is made here and handed on by move, and what the closure is lent
        // outlives the subscriber (`Drop`).
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            for (at, value) in [
                (Z_CONFIG_MODE_KEY, c"peer"),
                (Z_CONFIG_LISTEN_KEY, endpoint),
            ] {
                let stated = zp_config_insert(z_config_loan_mut(&mut cfg), at, value.as_ptr());
                assert_eq!(stated, Z_OK, "{value:?}");
            }
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "a member of {endpoint:?} opens"
            );
            let heard = Box::<Heard>::default();
            let mut closure = std::mem::zeroed();
            let context = std::ptr::from_ref::<Heard>(&heard).cast_mut().cast();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_sample), None, context),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&key()),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            Self {
                session,
                subscriber,
                heard,
            }
        }
    }

    /// What a put of `says` on [`KEY`] answers.
    fn puts(&self, says: &CStr) -> ZResult {
        // SAFETY: the payload is a local moved in, and the session and the key stand for the calls.
        unsafe {
            let mut payload = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, says.as_ptr()), Z_OK);
            z_put(
                z_session_loan(&self.session),
                z_view_keyexpr_loan(&key()),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            )
        }
    }

    fn heard(&self, says: &CStr) -> bool {
        self.heard.lock().unwrap().contains(says.to_bytes())
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        // SAFETY: the subscriber and the session this owns, each let go of once.
        unsafe {
            z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber));
            z_close(z_session_loan_mut(&mut self.session), std::ptr::null());
            z_session_drop(z_session_move(&mut self.session));
        }
    }
}

/// Each of `pair` hears a put of the other that says `says`, made until it does.
fn hear_each_other(pair: &[Member; 2], says: &CStr, when: &str) {
    stall::until(format_args!("both members to be heard {when}"), || {
        if pair.iter().all(|member| member.heard(says)) {
            return true;
        }
        for member in pair {
            member.puts(says);
        }
        false
    });
}

/// Name the device `from` `to`: as it runs, or down and up again on a kernel that names one only
/// while it is down.
fn rename(from: &str, to: &str) {
    let live = Command::new("ip")
        .args(["link", "set", from, "name", to])
        .output()
        .expect("run ip");
    if !live.status.success() {
        ip(&format!("link set {from} down"));
        ip(&format!("link set {from} name {to}"));
        ip(&format!("link set {to} up"));
    }
}

/// Both members put until the host refuses each a put, so each has met the device's absence.
fn meet_the_absence(pair: &[Member; 2]) {
    stall::until("a put of each member to be refused", || {
        pair.iter().all(|member| member.puts(c"away") != Z_OK)
    });
}

/// Two members of the group `endpoint` names on `wzmove0`, which holds `first`, hear each other
/// again each time the device was gone and came back holding one of `then`; and first where it is
/// back at `first` before either put anything, so that no send met an address the host lacks.
fn follow(endpoint: &CStr, first: &str, then: &[(&str, &CStr)]) {
    device("wzmove0", &[first]);
    let pair = [Member::of(endpoint), Member::of(endpoint)];
    hear_each_other(&pair, c"before", "on the device as it was");
    ip("link del wzmove0");
    device("wzmove0", &[first]);
    hear_each_other(&pair, c"unmet", "on a device made again unseen");
    for (address, says) in then {
        ip("link del wzmove0");
        meet_the_absence(&pair);
        device("wzmove0", &[address]);
        hear_each_other(&pair, says, &format!("on the device back at {address}"));
    }
    drop(pair);
    ip("link del wzmove0");
}

/// A group on the device an endpoint names is heard again on that name's device once it comes back
/// with another address, IPv4 or IPv6, and with the address it had. Turned red by a socket that
/// tells the refusal of a send from an address no interface holds as the loss of that datagram
/// alone (`wz_runtime_posix::datagram_loss::of_group_send`), which waits for the address to come
/// back, and by one that tells an IPv6 send by an interface that is gone so
/// (`wz_runtime_posix::net::egress_left_v6`), whose address came back on another.
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_device_to_another_address() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_device_to_another_address),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    follow(
        c"udp/239.255.77.81:7447#iface=wzmove0",
        "10.251.31.1/24",
        &[
            ("10.251.31.1/24", c"with the same address"),
            ("10.251.31.2/24", c"with another address"),
        ],
    );
    follow(
        c"udp/[ff05::4d51]:7447#iface=wzmove0",
        "fd00:77:81::1/64",
        &[
            ("fd00:77:81::1/64", c"with the same address"),
            ("fd00:77:81::2/64", c"with another address"),
        ],
    );
}

/// A group on a device that stays while its address goes: the member sends from the address the
/// device holds then, one it held already or one given to it after, and is heard. Turned red as
/// the test above.
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_device_past_an_address_taken_from_it() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_device_past_an_address_taken_from_it),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let endpoint = c"udp/239.255.77.82:7447#iface=wzmove0";
    device("wzmove0", &["10.251.32.1/24", "10.251.33.1/24"]);
    let pair = [Member::of(endpoint), Member::of(endpoint)];
    hear_each_other(&pair, c"before", "from the first address");
    ip("addr del 10.251.32.1/24 dev wzmove0");
    hear_each_other(&pair, c"from the second", "from the second address");
    ip("addr del 10.251.33.1/24 dev wzmove0");
    meet_the_absence(&pair);
    hold("wzmove0", "10.251.34.1/24");
    hear_each_other(&pair, c"from a third", "from an address given to it after");
    drop(pair);

    // An IPv6 send names no address the host must hold, so the kernel refuses none here.
    hold("wzmove0", "fd00:77:82::1/64");
    let endpoint = c"udp/[ff05::4d52]:7447#iface=wzmove0";
    let pair = [Member::of(endpoint), Member::of(endpoint)];
    hear_each_other(&pair, c"before", "from the first IPv6 address");
    ip("addr del fd00:77:82::1/64 dev wzmove0");
    hold("wzmove0", "fd00:77:82::2/64");
    hear_each_other(
        &pair,
        c"after",
        "past an IPv6 address taken from the device",
    );
}

/// A group whose endpoint's name goes to a device that was there all along, the one it named gone:
/// the members are heard on the device of that name. Turned red as the first test here.
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_devices_name_to_another_device() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_devices_name_to_another_device),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    for (endpoint, first, other) in [
        (
            c"udp/239.255.77.83:7447#iface=wzmove0",
            "10.251.35.1/24",
            "10.251.36.1/24",
        ),
        (
            c"udp/[ff05::4d53]:7447#iface=wzmove0",
            "fd00:77:83::1/64",
            "fd00:77:84::1/64",
        ),
    ] {
        device("wzother0", &[]);
        device("wzmove0", &[first]);
        let pair = [Member::of(endpoint), Member::of(endpoint)];
        hear_each_other(&pair, c"before", "on the first device of the name");
        ip("link del wzmove0");
        meet_the_absence(&pair);
        ip("link set wzother0 down");
        ip("link set wzother0 name wzmove0");
        ip("link set wzmove0 up");
        hold("wzmove0", other);
        hear_each_other(&pair, c"after", "on the other device of the name");
        drop(pair);
        ip("link del wzmove0");
    }
}

/// A group whose endpoint's name goes to another device while the one it named stays up under
/// another name, holding its address: a member that opens on the name's device after it hears the
/// two that were there, and they hear it. No send of theirs is refused, so nothing but the name
/// says it. Turned red by a member that does not ask for the name again at its beacon
/// (`GroupPump::look_at_interface`), or that asks for the address alone
/// (`wz_runtime_posix::interfaces::name_moved`).
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_follows_its_devices_name_past_a_device_that_stays() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_follows_its_devices_name_past_a_device_that_stays),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    for (endpoint, first, other) in [
        (
            c"udp/239.255.77.84:7447#iface=wzmove0",
            "10.251.37.1/24",
            "10.251.38.1/24",
        ),
        (
            c"udp/[ff05::4d54]:7447#iface=wzmove0",
            "fd00:77:85::1/64",
            "fd00:77:86::1/64",
        ),
    ] {
        device("wzmove0", &[first]);
        device("wzother0", &[other]);
        let pair = [Member::of(endpoint), Member::of(endpoint)];
        hear_each_other(&pair, c"before", "on the first device of the name");
        rename("wzmove0", "wzold0");
        rename("wzother0", "wzmove0");
        let late = Member::of(endpoint);
        let says = [c"from the first", c"from the second"];
        stall::until("the members to meet on the name's device", || {
            if says.iter().all(|says| late.heard(says))
                && pair.iter().all(|member| member.heard(c"from the late"))
            {
                return true;
            }
            for (member, says) in pair.iter().zip(says) {
                member.puts(says);
            }
            late.puts(c"from the late");
            false
        });
        drop((pair, late));
        ip("link del wzmove0");
        ip("link del wzold0");
    }
}

/// The far ends of the links `session` holds, as `z_link_dst` names them.
#[cfg(feature = "connectivity")]
fn far_ends(session: &z_owned_session_t) -> Vec<String> {
    use wz_capi_pico::connectivity::{
        z_closure_link, z_closure_link_move, z_info_links, z_link_dst, z_loaned_link_t,
    };
    use wz_capi_pico::{
        z_owned_string_t, z_string_data, z_string_drop, z_string_len, z_string_loan, z_string_move,
    };
    unsafe extern "C" fn on_link(link: *mut z_loaned_link_t, context: *mut c_void) {
        let mut out: z_owned_string_t = std::mem::zeroed();
        assert_eq!(z_link_dst(link, &mut out), Z_OK);
        let string = z_string_loan(&out);
        let (data, len) = (z_string_data(string), z_string_len(string));
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len).to_vec();
        z_string_drop(z_string_move(&mut out));
        let ends = &*context.cast_const().cast::<Mutex<Vec<String>>>();
        ends.lock()
            .unwrap()
            .push(String::from_utf8(bytes).expect("a locator of UTF-8"));
    }
    let ends: Mutex<Vec<String>> = Mutex::default();
    // SAFETY: a local closure whose context outlives the walk, which consumes it.
    unsafe {
        let mut each = std::mem::zeroed();
        let context = std::ptr::from_ref(&ends).cast_mut().cast();
        assert_eq!(
            z_closure_link(&mut each, Some(on_link), None, context),
            Z_OK
        );
        assert_eq!(
            z_info_links(
                z_session_loan(session),
                z_closure_link_move(&mut each),
                std::ptr::null_mut()
            ),
            Z_OK
        );
    }
    ends.into_inner().unwrap()
}

/// A group on a device that stays while its IPv6 address goes for another: each member is known to
/// the other by the address the device holds now. The kernel refuses no send from the one it lost,
/// so the members hear each other all along. Turned red by a member that does not ask for the
/// address again at its beacon (`wz_runtime_posix::interfaces::name_moved`).
#[cfg(feature = "connectivity")]
#[test]
#[ignore = "builds a network of its own (Layer M runs it)"]
fn a_member_sends_from_the_ipv6_address_its_device_holds_now() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_member_sends_from_the_ipv6_address_its_device_holds_now),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let endpoint = c"udp/[ff05::4d55]:7447#iface=wzmove0";
    device("wzmove0", &["fd00:77:87::1/64"]);
    let pair = [Member::of(endpoint), Member::of(endpoint)];
    let known_by = |address: &str| {
        stall::until(format_args!("each member to be known by {address}"), || {
            pair.iter()
                .all(|member| (far_ends(&member.session).iter()).any(|end| end.contains(address)))
        });
    };
    known_by("[fd00:77:87::1]");
    hold("wzmove0", "fd00:77:87::2/64");
    ip("addr del fd00:77:87::1/64 dev wzmove0");
    known_by("[fd00:77:87::2]");
    hear_each_other(&pair, c"after", "from the address the device holds now");
}
