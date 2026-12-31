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
//!
//! A last test joins three sessions over the groups of the streams (`crate::streams`) and reads
//! what each hears of the others.
//!
//! The session is driven by the program on the program's time (`crate::world`), stepped from the
//! test's thread, so every wait is a count of turns.

#![cfg(all(
    feature = "session-groups",
    feature = "app-transport",
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::group_peers::{members, pico_join};
use crate::program_transports::ProgramTransports;
use crate::streams::Streams;
use crate::world::{Node, World};
use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_datagram_facts_t, zext_datagram_meta_t,
    zext_internal_transport_check, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_loan, zext_transport_received,
    zext_transport_storage_size, zext_transport_t, ZEXT_DATAGRAM_FACT_DESTINATION,
    ZEXT_LINK_CLOSED, ZEXT_LINK_GROUP, ZEXT_LINK_OK,
};
#[cfg(feature = "config-limits")]
use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::result::{ZResult, ZEXT_ERR_GROUP_DESTINATION_UNKNOWN};
use wz_capi_pico::session_groups::{
    zext_config_group, zext_group_options_default, zext_group_options_t,
};
#[cfg(feature = "config-limits")]
use wz_capi_pico::session_step::zext_session_step;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_declare_subscriber, z_loaned_sample_t, z_owned_config_t,
    z_owned_slice_t, z_owned_subscriber_t, z_put, z_sample_payload, z_session_loan, z_slice_data,
    z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_subscriber_drop, z_subscriber_move,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::program_storage::ProgramStorage;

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
    /// Where the transport lies, given back in its `drop`.
    place: Mutex<Option<ProgramStorage>>,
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
        let meta = zext_datagram_meta_t {
            struct_size: core::mem::size_of::<zext_datagram_meta_t>(),
            source: source.as_ptr(),
            destination: core::ptr::null(),
            iface: core::ptr::null(),
        };
        assert_eq!(
            self.transports.call(0, |transport| unsafe {
                zext_transport_received(transport, link, join.as_ptr(), join.len(), &meta)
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
    drop(net.place.lock().unwrap().take());
    net.drops.fetch_add(1, Ordering::SeqCst);
}

/// The program's transport over `net`, owned at a stable address, its table stating `facts`.
fn make_transport(net: &Arc<Net>, facts: zext_datagram_facts_t) -> *mut zext_owned_transport_t {
    let place = ProgramStorage::of(zext_transport_storage_size);
    let storage = (place.at(), place.bytes());
    assert!(
        net.place.lock().unwrap().replace(place).is_none(),
        "one transport over a net"
    );
    let calls = zext_transport_t {
        struct_size: core::mem::size_of::<zext_transport_t>(),
        context: Arc::into_raw(Arc::clone(net)) as *mut c_void,
        open: Some(on_open),
        send: Some(on_send),
        close: Some(on_close),
        drained: Some(on_drained),
        drop: Some(on_drop),
        datagram_facts: facts,
        reserved: [0; core::mem::size_of::<usize>() - 4],
    };
    let owned = net.transports.make(0, &calls, storage);
    assert!(unsafe { zext_internal_transport_check(owned) });
    owned
}

/// A session of `world` over `transport` in the key's group, with the row `options` states
/// beside it.
unsafe fn open_two_groups(
    world: &World,
    transport: *mut zext_owned_transport_t,
    options: &zext_group_options_t,
) -> Node {
    open_beside(world, transport, ROW_GROUP, options)
        .expect("a session of two groups opens over the program's transport")
}

/// A session of `world` over `transport` in the key's group with a row of `row` and `options`
/// beside it, or what `z_open` answered when it refused.
unsafe fn open_beside(
    world: &World,
    transport: *mut zext_owned_transport_t,
    row: &CStr,
    options: &zext_group_options_t,
) -> Result<Node, ZResult> {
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
    world.open(&mut cfg)
}

/// Options of this build's size, every member at its default.
fn default_options() -> zext_group_options_t {
    let mut options: zext_group_options_t = unsafe { std::mem::zeroed() };
    options.struct_size = core::mem::size_of::<zext_group_options_t>();
    unsafe { zext_group_options_default(&mut options) };
    options
}

/// Close `session` and let the program's transport go: with no thread of the session's left,
/// its last reference goes with the program's.
fn close(world: &World, net: &Arc<Net>, session: Node) {
    world.close(session);
    let_go(net);
}

/// Let the program's transport go, which nothing else holds now.
fn let_go(net: &Arc<Net>) {
    assert!(
        net.transports.drop_transport(0),
        "the transport was made and is dropped once"
    );
    assert_eq!(
        net.drops.load(Ordering::SeqCst),
        1,
        "the transport's drop ran with the program's reference"
    );
}

/// Each group is a link of its own, opened with its own locator, and its Join advertises what its
/// row states: the row's batch on the row's link, the session's on the key's. A peer's Join is
/// judged by the group of the link it came on: one at the row's batch is a member there, and the
/// same Join handed on the key's link, whose batch is another, is not. Turned red by an open that
/// joins only the key's group, hands the program one link for both, builds the row's join of the
/// session's profile alone, or judges a datagram by another group than its link's.
#[test]
#[cfg(feature = "link-udp")]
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
    let world = World::new();
    unsafe {
        let session = open_two_groups(&world, transport, &options);
        let (key, row) = (net.link_of(KEY_GROUP), net.link_of(ROW_GROUP));
        assert_ne!(key, row, "each group is a link of its own");
        assert_eq!(
            net.groups.lock().unwrap().len(),
            2,
            "and no other link is opened"
        );
        world.until("a Join on each group's link", || {
            net.join_batch(key).is_some() && net.join_batch(row).is_some()
        });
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
        world.until("the row's peer to be a member", || {
            members(&session).contains(&vec![0xa5; 16])
        });
        assert!(
            !members(&session).contains(&vec![0x5a; 16]),
            "a Join of the row's batch on the key's link is judged by the key's group"
        );
        close(&world, &net, session);
    }
}

/// A row of one member admits the first peer whose Join it hears and turns the second away, while
/// the key's group, which caps none, admits two. Turned red by an open that drops the row's member
/// cap on the way to the engine, or applies it to every group of the session.
#[test]
#[cfg(feature = "link-udp")]
fn a_row_of_one_member_turns_the_second_peer_away() {
    let _program = crate::programs::admit();
    let net = Arc::new(Net::default());
    let transport = make_transport(&net, 0);
    let own =
        u16::try_from(wz_session_core::limits::SessionLimits::BUILD.pico_multicast_batch_bytes())
            .expect("the group batch fits the two bytes a Join states it in");
    let mut options = default_options();
    options.members = 1;
    let world = World::new();
    unsafe {
        let session = open_two_groups(&world, transport, &options);
        let (key, row) = (net.link_of(KEY_GROUP), net.link_of(ROW_GROUP));
        net.hand_join(row, [0x11; 16], own, c"udp/192.0.2.11:7448");
        world.until("the row's first peer", || {
            members(&session).contains(&vec![0x11; 16])
        });
        net.hand_join(row, [0x12; 16], own, c"udp/192.0.2.12:7448");
        net.hand_join(key, [0x21; 16], own, c"udp/192.0.2.21:7447");
        net.hand_join(key, [0x22; 16], own, c"udp/192.0.2.22:7447");
        world.until("both of the key's peers", || {
            let known = members(&session);
            known.contains(&vec![0x21; 16]) && known.contains(&vec![0x22; 16])
        });
        // The row's second Join was handed before the key's; it is given turns past them.
        world.for_ms(500);
        let known = members(&session);
        assert!(
            !known.contains(&vec![0x12; 16]),
            "the row's second peer is turned away: {known:?}"
        );
        assert_eq!(known.len(), 3, "the row's one and the key's two: {known:?}");
        close(&world, &net, session);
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
        let world = World::new();
        unsafe {
            match open_beside(&world, transport, SAME_PORT_GROUP, &options) {
                Ok(session) => {
                    assert_eq!(Z_OK, answer, "facts {facts}");
                    let (key, row) = (net.link_of(KEY_GROUP), net.link_of(SAME_PORT_GROUP));
                    assert_ne!(key, row, "each group is a link of its own");
                    close(&world, &net, session);
                }
                Err(refused) => {
                    assert_eq!(refused, answer, "facts {facts}");
                    let_go(&net);
                }
            }
        }
    }
}

/// The payloads a member's subscriber was handed.
type Heard = Mutex<Vec<Vec<u8>>>;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    assert_eq!(z_bytes_to_slice(z_sample_payload(sample), &mut slice), Z_OK);
    let loaned = z_slice_loan(&slice);
    let payload = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned)).to_vec();
    z_slice_drop(z_slice_move(&mut slice));
    let heard = &*context.cast_const().cast::<Heard>();
    heard.lock().unwrap().push(payload);
}

/// A view of the key every member puts on and subscribes to.
unsafe fn spoken_on() -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        z_view_keyexpr_from_str(&mut view, c"demo/session-groups".as_ptr()),
        Z_OK
    );
    view
}

/// A session of `world` of the config keys `stated` and in the group of each of `rows` over
/// `streams`, and its subscriber, which writes what it is handed to `heard`.
unsafe fn member(
    world: &World,
    streams: &Arc<Streams>,
    stated: &[(u8, &CStr)],
    rows: &[&CStr],
    heard: &Heard,
) -> (Node, z_owned_subscriber_t) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for row in rows {
        assert_eq!(
            zext_config_group(
                z_config_loan_mut(&mut cfg),
                std::ptr::null(),
                row.as_ptr(),
                std::ptr::null()
            ),
            Z_OK
        );
    }
    let node = streams
        .open_with(world, &mut cfg, stated)
        .expect("a member opens");
    let mut closure = std::mem::zeroed();
    let context = core::ptr::from_ref(heard).cast_mut().cast();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), None, context),
        Z_OK
    );
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(&*node),
            &mut subscriber,
            z_view_keyexpr_loan(&spoken_on()),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    (node, subscriber)
}

/// Put `says` from `node` on the key every member subscribes to: what `z_put` answered.
unsafe fn put(node: &Node, says: &CStr) -> ZResult {
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, says.as_ptr()), Z_OK);
    z_put(
        z_session_loan(&**node),
        z_view_keyexpr_loan(&spoken_on()),
        z_bytes_move(&mut payload),
        std::ptr::null(),
    )
}

/// [`put`] taken by the session.
unsafe fn say(node: &Node, says: &CStr) {
    assert_eq!(put(node, says), Z_OK, "a put {says:?}");
}

/// Whether `heard` holds what `says` says.
fn holds(heard: &Heard, says: &CStr) -> bool {
    let heard = heard.lock().unwrap();
    heard.iter().any(|told| told == says.to_bytes())
}

/// Have a session of `stated` and `rows` and each session of `ends` hear each other: what the
/// session puts reaches every end, and what each end puts reaches the session. The ends open first,
/// but one that dials, which opens once the session is there to take it.
#[cfg(all(feature = "link-udp", feature = "link-tcp"))]
unsafe fn heard_by_every_end(stated: &[(u8, &CStr)], rows: &[&CStr], ends: &[(u8, &CStr)]) {
    const SAID: [&CStr; 4] = [c"end 0", c"end 1", c"end 2", c"end 3"];
    let world = World::new();
    let streams = Streams::new();
    let at_session = Heard::default();
    let at_ends: Vec<Heard> = ends.iter().map(|_| Heard::default()).collect();
    let open_ends = |dialling: bool| -> Vec<_> {
        let of = ends.iter().zip(&at_ends).enumerate();
        of.filter(|(_, ((key, _), _))| (*key == Z_CONFIG_CONNECT_KEY) == dialling)
            .map(|(at, (end, heard))| {
                (
                    at,
                    member(&world, &streams, core::slice::from_ref(end), &[], heard),
                )
            })
            .collect()
    };
    let mut opened = open_ends(false);
    let (session, mut subscriber) = member(&world, &streams, stated, rows, &at_session);
    opened.extend(open_ends(true));
    world.every_until(
        "each end and the session to hear each other",
        500,
        || {
            say(&session, c"of the session");
            for (at, (end, _)) in &opened {
                say(end, SAID[*at]);
            }
        },
        || {
            at_ends.iter().all(|heard| holds(heard, c"of the session"))
                && (0..ends.len()).all(|at| holds(&at_session, SAID[at]))
        },
    );
    z_subscriber_drop(z_subscriber_move(&mut subscriber));
    world.close(session);
    for (_, (end, mut subscriber)) in opened {
        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        world.close(end);
    }
}

/// A session that dials and listens on nothing holds each link it dials beside each group its rows
/// name, a client as a peer: the values of the session and of each end cross every one of them.
/// Turned red by a group's join that takes a row of the session's link admission, which has one
/// for each link the session dials: the link dialled last is then refused in its handshake.
#[test]
#[cfg(all(feature = "link-udp", feature = "link-tcp"))]
fn a_session_holds_the_links_it_dials_beside_the_groups_of_its_rows() {
    let _program = crate::programs::admit_sessions(5);
    let other = Streams::at(7450);
    let links = [Streams::LOCATOR, other.as_c_str()];
    let groups = [ROW_GROUP, KEY_GROUP];
    for (mode, joined, dialled) in [(c"peer", 1, 1), (c"client", 1, 1), (c"peer", 2, 2)] {
        let mut stated = vec![(Z_CONFIG_MODE_KEY, mode)];
        stated.extend(
            links[..dialled]
                .iter()
                .map(|at| (Z_CONFIG_CONNECT_KEY, *at)),
        );
        let listening = links[..dialled].iter().chain(&groups[..joined]);
        let ends: Vec<_> = listening.map(|at| (Z_CONFIG_LISTEN_KEY, *at)).collect();
        // SAFETY: each handle is made and let go of once in the call.
        unsafe { heard_by_every_end(&stated, &groups[..joined], &ends) };
    }
}

/// A session that listens on a group and states a locator to dial holds the two, with a row's group
/// beside them or none: the values of the session and of each end cross both. Turned red by an open
/// that joins the group its listen key names and dials nothing.
#[test]
#[cfg(all(feature = "link-udp", feature = "link-tcp"))]
fn a_session_holds_the_link_it_dials_beside_the_group_it_listens_on() {
    let _program = crate::programs::admit_sessions(4);
    let stated = [
        (Z_CONFIG_MODE_KEY, c"peer"),
        (Z_CONFIG_LISTEN_KEY, KEY_GROUP),
        (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
    ];
    let ends = [Streams::LOCATOR, KEY_GROUP, ROW_GROUP].map(|at| (Z_CONFIG_LISTEN_KEY, at));
    for rows in [&[][..], &[ROW_GROUP]] {
        // SAFETY: each handle is made and let go of once in the call.
        unsafe { heard_by_every_end(&stated, rows, &ends[..2 + rows.len()]) };
    }
}

/// What a dialler of [`dialled_in_turn`] ended with: what its last step answered, and its put
/// after it.
#[cfg(all(feature = "link-udp", feature = "link-tcp", feature = "config-limits"))]
type Answered = (ZResult, ZResult);

/// Have four clients dial, one after another, a listener that admits two links beside the groups
/// of `rows`: how many of the values they put it heard, and what each client was answered. The
/// clients are stepped apart from the world's turns, which hold every step to `Z_OK`: one whose
/// link the listener refused is told so by its step.
#[cfg(all(feature = "link-udp", feature = "link-tcp", feature = "config-limits"))]
unsafe fn dialled_in_turn(rows: &[&CStr]) -> (usize, Vec<Answered>) {
    let stated = [
        (Z_CONFIG_MODE_KEY, c"peer"),
        (ZEXT_CONFIG_LIMITS_KEY, c"MAX_ACCEPT_PENDING=1,MAX_FACES=2"),
        (Z_CONFIG_LISTEN_KEY, Streams::LOCATOR),
    ];
    let world = World::new();
    let streams = Streams::new();
    let heard = Heard::default();
    let (listener, mut subscriber) = member(&world, &streams, &stated, rows, &heard);
    let mut diallers: Vec<(World, Node)> = Vec::new();
    let step = |diallers: &[(World, Node)]| -> Vec<ZResult> {
        world.turn();
        let stepped = diallers.iter().map(|(own, node)| {
            own.advance_ms(crate::world::TURN_MS);
            zext_session_step(z_session_loan(&**node), 0, std::ptr::null_mut())
        });
        stepped.collect()
    };
    let mut answers = Vec::new();
    for _ in 0..4 {
        let own = World::new();
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let dial = [(Z_CONFIG_CONNECT_KEY, Streams::LOCATOR)];
        let node = streams.open_with(&own, &mut cfg, &dial);
        diallers.push((own, node.expect("the open returns with its dial under way")));
        for _ in 0..100 {
            answers = step(&diallers);
        }
    }
    let answers = answers.into_iter().zip(&diallers);
    let answers = answers.map(|(step, (_, node))| (step, put(node, c"of a dialler")));
    let answers = answers.collect();
    for _ in 0..100 {
        step(&diallers);
    }
    let taken = heard.lock().unwrap().len();
    z_subscriber_drop(z_subscriber_move(&mut subscriber));
    for (own, node) in diallers {
        own.close(node);
    }
    world.close(listener);
    (taken, answers)
}

/// A listener takes as many links as its limits admit whatever groups its rows name, and answers
/// each dialler past them as it does with no group. Turned red by a group's join that takes a row
/// of the session's link admission.
#[test]
#[cfg(all(feature = "link-udp", feature = "link-tcp", feature = "config-limits"))]
fn a_listener_takes_the_links_its_limits_admit_beside_its_groups() {
    let _program = crate::programs::admit_sessions(5);
    // SAFETY: each handle is made and let go of once in each call.
    unsafe {
        let alone = dialled_in_turn(&[]);
        assert_eq!(alone.0, 2, "the links the limits admit: {:?}", alone.1);
        for rows in [&[ROW_GROUP][..], &[ROW_GROUP, KEY_GROUP]] {
            assert_eq!(
                dialled_in_turn(rows),
                alone,
                "beside {} group(s)",
                rows.len()
            );
        }
    }
}

/// What the reports of a session's puts said of each of its ends: how many sends of the group and of
/// the link were taken, and how many of each were dropped.
#[cfg(all(
    feature = "link-udp",
    feature = "link-tcp",
    feature = "publication-fallback"
))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Told {
    taken: [usize; 2],
    dropped: [usize; 2],
}

/// Put `says` from `node`, droppable, with both reports asked for: what the write came to, each of
/// its sends added to `told`, the group's first and the link's second.
#[cfg(all(
    feature = "link-udp",
    feature = "link-tcp",
    feature = "publication-fallback"
))]
unsafe fn put_told(node: &Node, says: &CStr, told: &mut Told) -> u8 {
    use wz_capi_pico::link_report::{zext_link_outcome_t, zext_link_report_t};
    use wz_capi_pico::publication::{
        zext_put, zext_put_options_t, zext_send_report_t, ZEXT_SEND_DROPPED, ZEXT_SEND_SENT,
    };
    use wz_capi_pico::{z_put_options_default, z_put_options_t};
    /// pico's: a put dropped where its link has no room.
    const Z_CONGESTION_CONTROL_DROP: wz_capi_pico::qos::z_congestion_control_t = 0;

    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, says.as_ptr()), Z_OK);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = Z_CONGESTION_CONTROL_DROP;
    let mut entries: [zext_link_outcome_t; 2] = std::mem::zeroed();
    let mut links: zext_link_report_t = std::mem::zeroed();
    links.struct_size = size_of::<zext_link_report_t>();
    links.entries = entries.as_mut_ptr();
    links.capacity = entries.len();
    let mut report: zext_send_report_t = std::mem::zeroed();
    report.struct_size = size_of::<zext_send_report_t>();
    let ext = zext_put_options_t {
        report: &mut report,
        link_report: &mut links,
        ..zext_put_options_t::default()
    };
    // What a drop answers is a policy's (`peer-drop-told`); the reports say it under each.
    let _ = zext_put(
        z_session_loan(&**node),
        z_view_keyexpr_loan(&spoken_on()),
        z_bytes_move(&mut payload),
        &options,
        &ext,
    );
    assert_eq!(links.past_capacity, 0, "a send for the group and the link");
    for entry in &entries[..links.count] {
        let end = usize::from(entry.node.id != [0; 16]);
        match entry.outcome {
            ZEXT_SEND_SENT => told.taken[end] += 1,
            ZEXT_SEND_DROPPED => told.dropped[end] += 1,
            other => panic!("a send to an end that stands came to {other}"),
        }
    }
    report.outcome
}

/// Each droppable put of a session in a group, alone or beside a link it dials, is heard by each end
/// its report says took it and by no other: what the ends heard and what the reports say was
/// dropped are together every put made. The write is said sent where some end took it and dropped
/// where none did. The group has no more room first, then room again as the link's peer stops
/// reading, so an end drops a put with the other taking it and with none. The CONTROLS are that puts
/// were taken before each end was full and that each end dropped some. Turned red by a put that
/// left on the group said to be dropped, as one its links had no room for
/// (`ReportOut::found_no_room`), or by one dropped said to be sent.
#[test]
#[cfg(all(
    feature = "link-udp",
    feature = "link-tcp",
    feature = "publication-fallback"
))]
fn each_put_on_a_group_is_heard_or_told_dropped() {
    let _program = crate::programs::admit_sessions(3);
    use wz_capi_pico::publication::{ZEXT_SEND_DROPPED, ZEXT_SEND_SENT};
    /// More puts than an end of any test build holds unsent.
    const FILL_AT_MOST: usize = 5_000;
    const SAID: &CStr = c"a put whose reports are read";

    for beside in [false, true] {
        let world = World::new();
        let streams = Streams::new();
        // What a member has not read yet waits in the stack there, so no datagram is lost.
        streams.keep_refused(1 << 24);
        let [at_session, at_group, at_link] = [const { Heard::new(Vec::new()) }; 3];
        // SAFETY: each handle is made here and let go of once; what was heard outlives the
        // subscribers.
        unsafe {
            let mut opened = vec![member(
                &world,
                &streams,
                &[(Z_CONFIG_LISTEN_KEY, KEY_GROUP)],
                &[],
                &at_group,
            )];
            let mut stated = vec![
                (Z_CONFIG_MODE_KEY, c"peer"),
                (Z_CONFIG_LISTEN_KEY, KEY_GROUP),
            ];
            let link = streams.next_session();
            if beside {
                let listens = [(Z_CONFIG_LISTEN_KEY, Streams::LOCATOR)];
                opened.push(member(&world, &streams, &listens, &[], &at_link));
                stated.push((Z_CONFIG_CONNECT_KEY, Streams::LOCATOR));
            }
            let from = streams.next_session();
            opened.push(member(&world, &streams, &stated, &[], &at_session));
            let session = &opened[opened.len() - 1].0;
            world.every_until(
                "each end to hear the session",
                500,
                || say(session, c"first"),
                || holds(&at_group, c"first") && (!beside || holds(&at_link, c"first")),
            );

            let ends = 1 + usize::from(beside);
            let mut told = Told::default();
            let mut puts = 0;
            // Put until `end` drops one, and one more: what the last two came to.
            let mut fill = |told: &mut Told, end: usize| -> [u8; 2] {
                let before = told.dropped[end];
                loop {
                    let outcome = put_told(session, SAID, told);
                    puts += 1;
                    if told.dropped[end] > before {
                        assert!(
                            told.taken[end] > 0,
                            "CONTROL: end {end} took some, beside {beside}"
                        );
                        puts += 1;
                        return [outcome, put_told(session, SAID, told)];
                    }
                    assert_eq!(outcome, ZEXT_SEND_SENT, "beside {beside}, put {puts}");
                    assert!(puts < FILL_AT_MOST, "end {end} fills, beside {beside}");
                }
            };
            streams.give_room(from, Some(0));
            let last = fill(&mut told, 0);
            if beside {
                // The link has no room either, by then or by one put more.
                let _ = fill(&mut told, 1);
                let none = put_told(session, SAID, &mut told);
                assert_eq!(none, ZEXT_SEND_DROPPED, "neither end has room");
                streams.stop_reading(from, link, true);
                streams.give_room(from, None);
                world.for_ms(100);
                let before = told;
                let on_group = put_told(session, SAID, &mut told);
                assert_eq!(told.taken[0], before.taken[0] + 1, "the group has room");
                assert_eq!(told.dropped[1], before.dropped[1] + 1, "the link has none");
                assert_eq!(on_group, ZEXT_SEND_SENT, "the group took it");
                puts += 2;
                streams.stop_reading(from, link, false);
            } else {
                assert_eq!(last, [ZEXT_SEND_DROPPED; 2], "the one end has no room");
                streams.give_room(from, None);
                world.for_ms(100);
                let taken = put_told(session, SAID, &mut told);
                assert_eq!(taken, ZEXT_SEND_SENT, "the group has room");
                puts += 1;
            }
            // A put taken and lost, or heard with its report saying otherwise, comes in the turns
            // after.
            world.for_ms(1_000);
            let heard = [&at_group, &at_link].map(|heard| {
                let heard = heard.lock().unwrap();
                heard.iter().filter(|says| *says == SAID.to_bytes()).count()
            });
            assert_eq!(heard, told.taken, "beside {beside}: {told:?}");
            for end in 0..ends {
                assert_eq!(
                    heard[end] + told.dropped[end],
                    puts,
                    "end {end} beside {beside}: {told:?}"
                );
            }
            for (node, mut subscriber) in opened {
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.close(node);
            }
        }
    }
}

/// Three sessions, one in both groups and one in each: what the first puts is heard once by each
/// of the others, what each of them puts by the first alone, and nothing one group carried is
/// handed to the other, as zenoh-pico's peer forwards nothing between its transports. Turned red
/// by a put sent to the key's group alone or twice, a datagram of the row's link given to no
/// subscriber, or one passed on to the other group.
#[test]
#[cfg(all(feature = "link-udp", feature = "link-tcp"))]
fn a_session_in_two_groups_hears_each_and_the_groups_stay_apart() {
    let _program = crate::programs::admit_sessions(3);
    let world = World::new();
    let streams = Streams::new();
    let heard: [Heard; 3] = Default::default();
    // SAFETY: each handle is made here and let go of once; `heard` outlives the subscribers.
    unsafe {
        let groups = [
            (KEY_GROUP, &[ROW_GROUP][..]),
            (KEY_GROUP, &[]),
            (ROW_GROUP, &[]),
        ];
        let mut sessions: Vec<_> = groups
            .iter()
            .zip(&heard)
            .map(|((listen, rows), heard)| {
                let stated = [(Z_CONFIG_LISTEN_KEY, *listen)];
                member(&world, &streams, &stated, rows, heard)
            })
            .collect();
        world.until("each member to know the others of its groups", || {
            let known: Vec<usize> = sessions.iter().map(|(at, _)| members(at).len()).collect();
            known == [2, 1, 1]
        });
        let says: [&CStr; 3] = [c"of both", c"of the first", c"of the second"];
        for ((node, _), says) in sessions.iter().zip(says) {
            say(node, says);
        }
        let told = || {
            heard.each_ref().map(|heard| {
                let mut told = heard.lock().unwrap().clone();
                told.sort();
                told
            })
        };
        let all = |told: &[Vec<Vec<u8>>; 3]| told.iter().map(Vec::len).sum::<usize>() >= 4;
        world.until("every put to reach its group", || all(&told()));
        // What a session passed on from one group to the other would come in the turns after.
        world.for_ms(500);
        let [both, first, second] = says.map(|says| says.to_bytes().to_vec());
        assert_eq!(
            told(),
            [vec![first, second], vec![both.clone()], vec![both]]
        );
        for (node, mut subscriber) in sessions.drain(..) {
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.close(node);
        }
    }
}
