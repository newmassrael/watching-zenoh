// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! One session in several groups over a transport the program supplies, driven as a C program
//! drives it: the group the listen key names and a row `zext_config_group` adds beside it. The
//! test's transport records each link the session opens and each datagram it sends, and hands the
//! session zenoh-pico's Join of a peer on the link the test names. No socket is opened.
//!
//! What is asserted: each group is a link of its own, opened with its own locator; each link's
//! Join advertises the batch its row states; a peer's Join is judged by the group of the link it
//! came on; and a row's member cap turns away a Join past it while the other group admits more.

#![cfg(all(
    feature = "session-groups",
    feature = "app-transport",
    feature = "peer",
    feature = "query",
    feature = "queryable"
))]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::app_transport_doors::{members, pico_join};
use crate::program_transports::ProgramTransports;
use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_datagram_facts_t, zext_internal_transport_check,
    zext_link_kind_t, zext_link_result_t, zext_link_t, zext_owned_transport_t, zext_transport_loan,
    zext_transport_received, zext_transport_t, ZEXT_DATAGRAM_FACT_DESTINATION, ZEXT_LINK_CLOSED,
    ZEXT_LINK_GROUP, ZEXT_LINK_OK,
};
use wz_capi_pico::result::{ZResult, ZEXT_ERR_GROUP_DESTINATION_UNKNOWN};
use wz_capi_pico::session_groups::{
    zext_config_group, zext_group_options_default, zext_group_options_t,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};

/// The group the listen key names and the one a row adds. Synthetic: no socket is opened.
const KEY_GROUP: &CStr = c"udp/239.20.0.1:7447#iface=lan7";
const ROW_GROUP: &CStr = c"udp/239.20.0.2:7448#iface=lan7";
/// Another group on the key's port.
const SAME_PORT_GROUP: &CStr = c"udp/239.20.0.3:7447#iface=lan7";

/// The batch the row's Join advertises, under the session's own.
const ROW_BATCH: u16 = 1024;

/// What the session asked of the program's transport.
#[derive(Default)]
struct Net {
    transports: ProgramTransports,
    /// Each group link the session opened, with its locator.
    groups: Mutex<Vec<(zext_link_t, String)>>,
    /// Each datagram the session sent, with its link.
    sent: Mutex<Vec<(zext_link_t, Vec<u8>)>>,
    drops: AtomicUsize,
}

impl Net {
    /// The link the session opened for `locator`.
    fn link_of(&self, locator: &CStr) -> zext_link_t {
        let locator = locator.to_str().unwrap();
        self.groups
            .lock()
            .unwrap()
            .iter()
            .find(|(_, opened)| opened == locator)
            .map(|(link, _)| *link)
            .unwrap_or_else(|| panic!("the session opened no link for {locator}"))
    }

    /// The batch the first Join the session sent on `link` advertises, `None` while it sent none.
    fn join_batch(&self, link: zext_link_t) -> Option<Option<u16>> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|(on, _)| *on == link)
            .find_map(|(_, bytes)| wz_session_core::join_decode::decode_join(bytes))
            .map(|join| join.s.map(|s| s.batch_size))
    }

    /// Hand the session zenoh-pico's Join of `zid` at `batch` on `link`, from `source`.
    fn hand_join(&self, link: zext_link_t, zid: [u8; 16], batch: u16, source: &CStr) {
        let sn_res = wz_session_core::policy::SessionPolicy::from_build().sn_resolution() as u8;
        let join = pico_join(zid, batch, sn_res);
        assert_eq!(
            self.transports.call(0, |transport| unsafe {
                zext_transport_received(transport, link, join.as_ptr(), join.len(), source.as_ptr())
            }),
            Z_OK,
            "the transport takes the Join"
        );
    }
}

unsafe fn net<'a>(context: *mut c_void) -> &'a Net {
    &*(context as *const Net)
}

unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    if kind != ZEXT_LINK_GROUP {
        return ZEXT_LINK_CLOSED;
    }
    let locator = CStr::from_ptr(locator).to_string_lossy().into_owned();
    net(context).groups.lock().unwrap().push((link, locator));
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_send(
    context: *mut c_void,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    let bytes = std::slice::from_raw_parts(data, len).to_vec();
    net(context).sent.lock().unwrap().push((link, bytes));
    *written = len;
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_close(_context: *mut c_void, _link: zext_link_t) {}

unsafe extern "C" fn on_drained(_context: *mut c_void, _link: zext_link_t) {}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    let net = Arc::from_raw(context as *const Net);
    net.drops.fetch_add(1, Ordering::SeqCst);
}

/// The program's transport over `net`, owned at a stable address, its table stating `facts`.
fn make_transport(net: &Arc<Net>, facts: zext_datagram_facts_t) -> *mut zext_owned_transport_t {
    let calls = zext_transport_t {
        struct_size: core::mem::size_of::<zext_transport_t>(),
        context: Arc::into_raw(Arc::clone(net)) as *mut c_void,
        open: Some(on_open),
        send: Some(on_send),
        close: Some(on_close),
        drained: Some(on_drained),
        drop: Some(on_drop),
        datagram_facts: facts,
        reserved: 0,
    };
    let owned = net.transports.make(0, &calls);
    assert!(unsafe { zext_internal_transport_check(owned) });
    owned
}

/// A session over `transport` in the key's group, with the row `options` states beside it.
unsafe fn open_two_groups(
    transport: *mut zext_owned_transport_t,
    options: &zext_group_options_t,
) -> z_owned_session_t {
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        open_beside(transport, ROW_GROUP, options, &mut session),
        Z_OK,
        "a session of two groups opens over the program's transport"
    );
    session
}

/// What `z_open` answers for a session over `transport` in the key's group with a row of `row`
/// and `options` beside it, the session in `session` when it opens.
unsafe fn open_beside(
    transport: *mut zext_owned_transport_t,
    row: &CStr,
    options: &zext_group_options_t,
    session: &mut z_owned_session_t,
) -> ZResult {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let loaned = z_config_loan_mut(&mut cfg);
    assert_eq!(
        zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, KEY_GROUP.as_ptr()),
        Z_OK
    );
    assert_eq!(
        zext_config_set_transport(loaned, zext_transport_loan(transport)),
        Z_OK
    );
    assert_eq!(
        zext_config_group(loaned, c"row".as_ptr(), row.as_ptr(), options),
        Z_OK
    );
    z_open(session, z_config_move(&mut cfg), std::ptr::null())
}

/// Options of this build's size, every member at its default.
fn default_options() -> zext_group_options_t {
    let mut options: zext_group_options_t = unsafe { std::mem::zeroed() };
    options.struct_size = core::mem::size_of::<zext_group_options_t>();
    unsafe { zext_group_options_default(&mut options) };
    options
}

fn wait_until(what: &str, within: Duration, done: impl Fn() -> bool) {
    let deadline = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Close `session` and let the program's transport go.
unsafe fn close(net: &Arc<Net>, mut session: z_owned_session_t) {
    z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
    assert!(
        net.transports.drop_transport(0),
        "the transport was made and is dropped once"
    );
    wait_until("the transport to drop", Duration::from_secs(10), || {
        net.drops.load(Ordering::SeqCst) == 1
    });
}

/// Each group is a link of its own, opened with its own locator, and its Join advertises what its
/// row states: the row's batch on the row's link, the session's on the key's. A peer's Join is
/// judged by the group of the link it came on: one at the row's batch is a member there, and the
/// same Join handed on the key's link, whose batch is another, is not. Turned red by an open that
/// joins only the key's group, hands the program one link for both, builds the row's join of the
/// session's profile alone, or judges a datagram by another group than its link's.
#[test]
fn two_groups_ride_two_links_each_judged_by_its_own_row() {
    let _program = crate::programs::admit();
    let net = Arc::new(Net::default());
    let transport = make_transport(&net, 0);
    let own =
        u16::try_from(wz_session_core::limits::SessionLimits::BUILD.pico_multicast_batch_bytes())
            .expect("the group batch fits the two bytes a Join states it in");
    assert_ne!(own, ROW_BATCH, "the row states a batch of its own");
    let mut options = default_options();
    options.batch_bytes = ROW_BATCH;
    unsafe {
        let session = open_two_groups(transport, &options);
        let (key, row) = (net.link_of(KEY_GROUP), net.link_of(ROW_GROUP));
        assert_ne!(key, row, "each group is a link of its own");
        assert_eq!(
            net.groups.lock().unwrap().len(),
            2,
            "and no other link is opened"
        );
        wait_until(
            "a Join on each group's link",
            Duration::from_secs(10),
            || net.join_batch(key).is_some() && net.join_batch(row).is_some(),
        );
        assert_eq!(
            net.join_batch(row),
            Some(Some(ROW_BATCH)),
            "the row's Join states its batch"
        );
        assert_ne!(
            net.join_batch(key),
            Some(Some(ROW_BATCH)),
            "the key's states the session's"
        );
        net.hand_join(key, [0x5a; 16], ROW_BATCH, c"udp/192.0.2.3:7447");
        net.hand_join(row, [0xa5; 16], ROW_BATCH, c"udp/192.0.2.4:7448");
        wait_until(
            "the row's peer to be a member",
            Duration::from_secs(10),
            || members(&session).contains(&vec![0xa5; 16]),
        );
        assert!(
            !members(&session).contains(&vec![0x5a; 16]),
            "a Join of the row's batch on the key's link is judged by the key's group"
        );
        close(&net, session);
    }
}

/// A row of one member admits the first peer whose Join it hears and turns the second away, while
/// the key's group, which caps none, admits two. Turned red by an open that drops the row's member
/// cap on the way to the engine, or applies it to every group of the session.
#[test]
fn a_row_of_one_member_turns_the_second_peer_away() {
    let _program = crate::programs::admit();
    let net = Arc::new(Net::default());
    let transport = make_transport(&net, 0);
    let own =
        u16::try_from(wz_session_core::limits::SessionLimits::BUILD.pico_multicast_batch_bytes())
            .expect("the group batch fits the two bytes a Join states it in");
    let mut options = default_options();
    options.members = 1;
    unsafe {
        let session = open_two_groups(transport, &options);
        let (key, row) = (net.link_of(KEY_GROUP), net.link_of(ROW_GROUP));
        net.hand_join(row, [0x11; 16], own, c"udp/192.0.2.11:7448");
        wait_until("the row's first peer", Duration::from_secs(10), || {
            members(&session).contains(&vec![0x11; 16])
        });
        net.hand_join(row, [0x12; 16], own, c"udp/192.0.2.12:7448");
        net.hand_join(key, [0x21; 16], own, c"udp/192.0.2.21:7447");
        net.hand_join(key, [0x22; 16], own, c"udp/192.0.2.22:7447");
        wait_until("both of the key's peers", Duration::from_secs(10), || {
            let known = members(&session);
            known.contains(&vec![0x21; 16]) && known.contains(&vec![0x22; 16])
        });
        // The row's second Join was handed before the key's; it is given the time they took again.
        std::thread::sleep(Duration::from_millis(500));
        let known = members(&session);
        assert!(
            !known.contains(&vec![0x12; 16]),
            "the row's second peer is turned away: {known:?}"
        );
        assert_eq!(known.len(), 3, "the row's one and the key's two: {known:?}");
        close(&net, session);
    }
}

/// Two groups on one port over the program's transport: a table that states no datagram fact, as
/// every table built before the facts, is still refused, by the code of groups not told apart; one
/// that states each datagram's destination opens both, each a link of its own. Turned red by the
/// refusal answered with another code, a table of no fact let open, or a table that states the
/// destination refused as one that states none.
#[test]
fn two_groups_on_one_port_open_only_over_a_table_that_states_the_destination() {
    let _program = crate::programs::admit();
    let options = default_options();
    for (facts, answer) in [
        (0, ZEXT_ERR_GROUP_DESTINATION_UNKNOWN),
        (ZEXT_DATAGRAM_FACT_DESTINATION, Z_OK),
    ] {
        let net = Arc::new(Net::default());
        let transport = make_transport(&net, facts);
        unsafe {
            let mut session: z_owned_session_t = std::mem::zeroed();
            let rc = open_beside(transport, SAME_PORT_GROUP, &options, &mut session);
            assert_eq!(rc, answer, "facts {facts}");
            if rc == Z_OK {
                let (key, row) = (net.link_of(KEY_GROUP), net.link_of(SAME_PORT_GROUP));
                assert_ne!(key, row, "each group is a link of its own");
                close(&net, session);
            } else {
                assert!(
                    net.transports.drop_transport(0),
                    "the transport was made and is dropped once"
                );
                wait_until("the transport to drop", Duration::from_secs(10), || {
                    net.drops.load(Ordering::SeqCst) == 1
                });
            }
        }
    }
}
