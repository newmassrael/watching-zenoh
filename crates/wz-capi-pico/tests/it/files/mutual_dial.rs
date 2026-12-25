// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A node that restarts and dials the peer that had dialled it ends with ONE transport on each
//! side, and what each puts reaches the other.
//!
//! A pico config carrying `listen` and `connect` opens a session that is a peer. Session `a`
//! listens and dials `b`, a plain listener, and `b` goes. Under the `reconnect` policy
//! `at-once-then-interval` `a` dials the lost node again every second, as `zext/transport.h`
//! promises a dialled session: a node that listens on `b`'s port meanwhile is reached by that
//! redial. With nothing stated, or under `none`, `a` dials the lost node no more, as zenoh-pico's
//! peer, whose lease task only drops a peer it lost
//! (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `_zp_unicast_report_disconnected_peers(ztu, &dropped_peers);`): such a node is reached by
//! nothing. `b` then comes back, a node of a new zid on the same port, and dials `a`; where `a`
//! still redials, the two ends are each other's dialler and, admitting their links under the
//! `link-admission` policy, must keep the SAME one link, or each closes the link the other kept.
//! Either way each lists the other as its one transport.
//!
//! Two sessions cannot be opened at one moment to dial each other: a `z_open` that dials a port
//! nothing listens on yet fails, one attempt, as pico's does, and whichever opens first dials a
//! port the other has not bound. The restart is how this ABI reaches a pair whose first dialler
//! is the other node.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`), which holds the two dials under way and answers them so many turns
//! apart as the round says: each order of the two handshakes is a round and not a chance of the host.

// Two sessions that each listen and each dial the other: one transport apiece.
#![cfg(all(
    feature = "link-tcp",
    feature = "peer",
    feature = "connectivity",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::CStr;
use std::sync::Arc;

use wz_capi_pico::zid::z_info_zid;
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, z_session_loan, zp_config_insert,
    ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_SESSION_ZID_KEY, Z_EINVAL, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// The ports of the two nodes: `a`'s, and the one `b` listens on each time it comes.
const A_PORT: u16 = 7448;
const B_PORT: u16 = 7449;

/// Open a session of `world` that listens on `listen`, dials `connect` when given, and opens on
/// `zid`, the id `Z_CONFIG_SESSION_ZID_KEY` names, as a UUID; under the policies `stated` names,
/// each `(policy, value)`. What `z_open` answered when it refused.
unsafe fn open(
    world: &World,
    streams: &Arc<Streams>,
    listen: u16,
    connect: Option<u16>,
    zid: &CStr,
    stated: &[(&CStr, &CStr)],
) -> Result<Node, ZResult> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let loaned = z_config_loan_mut(&mut cfg);
    #[cfg(feature = "config-policy")]
    for (policy, value) in stated {
        assert_eq!(
            wz_capi_pico::config_policy::zext_config_set_policy(
                loaned,
                policy.as_ptr(),
                value.as_ptr(),
            ),
            Z_OK,
            "a test build's domain holds {policy:?} {value:?}"
        );
    }
    #[cfg(not(feature = "config-policy"))]
    assert!(stated.is_empty(), "the build states no policy");
    assert_eq!(
        zp_config_insert(loaned, Z_CONFIG_SESSION_ZID_KEY, zid.as_ptr()),
        Z_OK
    );
    let listen = Streams::at(listen);
    let connect = connect.map(Streams::at);
    let mut endpoints = vec![(Z_CONFIG_LISTEN_KEY, listen.as_c_str())];
    endpoints.extend(connect.as_deref().map(|at| (Z_CONFIG_CONNECT_KEY, at)));
    streams.open_with(world, &mut cfg, &endpoints)
}

/// The restart and the reads it makes: the transports each session lists and the samples each
/// hears, built where the test is: a build that admits its links, and whose config states the
/// policies each round opens under.
#[cfg(all(feature = "link-admission", feature = "config-policy"))]
mod restart {
    use super::*;

    use std::collections::BTreeSet;
    use std::ffi::c_void;
    use std::sync::Mutex;

    use wz_capi_pico::connectivity::{
        z_closure_transport, z_closure_transport_move, z_info_transports, z_loaned_transport_t,
        z_owned_closure_transport_t,
    };
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_subscriber, z_keyexpr_as_view_string, z_loaned_sample_t, z_owned_session_t,
        z_owned_subscriber_t, z_put, z_sample_keyexpr, z_string_data, z_string_len,
        z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t, z_view_string_loan, z_view_string_t,
    };

    use crate::streams::Answers;

    /// How many turns apart the two dials are answered at the most, either first: past those of a
    /// handshake, so the two cross at every step of it.
    #[cfg(feature = "reconnect-pace")]
    const APART: i32 = 6;

    /// How many turns the two handshakes take at the most, each message under way for one.
    const CROSSED: usize = 8;

    struct SetCtx {
        seen: Arc<Mutex<BTreeSet<String>>>,
    }

    unsafe extern "C" fn on_sample_record_keyexpr(
        sample: *const z_loaned_sample_t,
        ctx: *mut c_void,
    ) {
        let ctx = &*(ctx as *const SetCtx);
        let mut view: z_view_string_t = std::mem::zeroed();
        if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
            return;
        }
        let string = z_view_string_loan(&view);
        let (data, len) = (z_string_data(string), z_string_len(string));
        if data.is_null() {
            return;
        }
        if let Ok(key) = std::str::from_utf8(std::slice::from_raw_parts(data as *const u8, len)) {
            ctx.seen.lock().unwrap().insert(key.to_owned());
        }
    }

    unsafe extern "C" fn on_drop_set(ctx: *mut c_void) {
        drop(Box::from_raw(ctx as *mut SetCtx));
    }

    unsafe fn put(session: &z_owned_session_t, key: &CStr) {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut buf = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut buf, c"payload".as_ptr()), Z_OK);
        assert_eq!(
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut buf),
                std::ptr::null(),
            ),
            Z_OK
        );
    }

    /// A subscriber on `demo/**` of `session`, and the keys it has heard.
    unsafe fn hearing(
        session: &z_owned_session_t,
    ) -> (Arc<Mutex<BTreeSet<String>>>, z_owned_subscriber_t) {
        let seen = Arc::new(Mutex::new(BTreeSet::new()));
        let ctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample_record_keyexpr),
                Some(on_drop_set),
                ctx
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/**".as_ptr()), Z_OK);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(session),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        (seen, sub)
    }

    unsafe extern "C" fn on_transport(transport: *mut z_loaned_transport_t, ctx: *mut c_void) {
        let listed = &*(ctx as *const Mutex<Vec<[u8; 16]>>);
        listed.lock().unwrap().push((*transport).zid.id);
    }

    /// The zids of the transports `session` lists now: one for each remote node it is connected to.
    unsafe fn transports(session: &z_owned_session_t) -> Vec<[u8; 16]> {
        let listed: &'static Mutex<Vec<[u8; 16]>> = Box::leak(Box::default());
        let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
        assert_eq!(
            z_closure_transport(
                &mut closure,
                Some(on_transport),
                None,
                listed as *const Mutex<Vec<[u8; 16]>> as *mut c_void
            ),
            Z_OK
        );
        assert_eq!(
            z_info_transports(
                z_session_loan(session),
                z_closure_transport_move(&mut closure)
            ),
            Z_OK
        );
        let zids = std::mem::take(&mut *listed.lock().unwrap());
        zids
    }

    /// `a` listens and dials `b`; `b` goes, and under `at-once-then-interval` `a` dials again a node
    /// that listens on `b`'s port; a node of a new zid then takes the port and dials `a` while `a`
    /// redials it, the two dials answered at each number of turns apart. Both ends dial, so the pair
    /// admits its links (`link-admission` on, as zenoh's sessions do), and keeps one transport on
    /// each side that carries what each puts. Turned red by an admission rule that lets both links
    /// stand, or that has each end keep the link the other closes.
    #[cfg(feature = "reconnect-pace")]
    #[test]
    fn a_restarted_peer_that_dials_back_while_its_old_dialler_redials_keeps_one_transport() {
        let _program = crate::programs::admit();
        let stated = [
            (c"link-admission", c"on"),
            (c"reconnect", c"at-once-then-interval"),
        ];
        for apart in -APART..=APART {
            restart_rounds(&stated, Some(apart));
        }
    }

    /// `a`, a peer with nothing stated of its redial, or under `none`, listens and dials `b`; `b`
    /// goes, a listener on its port is reached by no redial of `a`'s, and a node of a new zid takes
    /// the port and dials `a`. The pair keeps the one transport that dial opened on each side, and
    /// the link carries what each puts.
    #[test]
    fn a_restarted_peer_that_dials_back_opens_the_one_transport_its_old_dialler_dials_no_more() {
        let _program = crate::programs::admit();
        restart_rounds(&[], None);
        #[cfg(feature = "reconnect-pace")]
        restart_rounds(&[(c"reconnect", c"none")], None);
    }

    /// Two rounds of the restart, `a` opened under the policies `stated` names. With `crossing`, `a`
    /// dials the node it lost again, and its dial of the restarted node and that node's of `a` are
    /// both under way before either is answered: `a`'s first, and the other so many turns after it,
    /// or before it by as many where the number is negative. Without it `a` dials no more.
    fn restart_rounds(stated: &[(&CStr, &CStr)], crossing: Option<i32>) {
        // The zids are stated: the restarted node's is lower than `a`'s in the first round and
        // higher in the second, which is the rule's two arms (a link refused, a held link replaced)
        // where both ends dial, and admits the one link whichever end holds the lower zid where one
        // does.
        const A: &CStr = c"80000000-0000-0000-0000-000000000001";
        const B: &CStr = c"40000000-0000-0000-0000-000000000002";
        const B_QUIET: &CStr = c"20000000-0000-0000-0000-000000000004";
        const B_AGAIN: [(&CStr, u8); 2] = [
            (c"10000000-0000-0000-0000-000000000003", 0x10),
            (c"f0000000-0000-0000-0000-000000000003", 0xf0),
        ];
        for (b_again_text, b_again_first) in B_AGAIN {
            let round =
                format!("{stated:?}, answered {crossing:?} turns apart, {b_again_first:#x}");
            let world = World::new();
            let streams = Streams::new();
            // SAFETY: fresh configs and sessions, each closed before the round ends.
            unsafe {
                // Every node of the round opens under `stated`: a link is admitted at both ends.
                let opened = |listen: u16, connect: Option<u16>, zid: &CStr| {
                    open(&world, &streams, listen, connect, zid, stated).expect("a node opens")
                };
                let b_at = Streams::at(B_PORT);
                let b = opened(B_PORT, None, B);
                let a_index = streams.next_session();
                let a = opened(A_PORT, Some(B_PORT), A);
                let a_zid = z_info_zid(z_session_loan(&*a)).id;
                let b_zid = z_info_zid(z_session_loan(&*b)).id;
                world.until("a to list the node it dialled", || {
                    transports(&a) == [b_zid] && transports(&b) == [a_zid]
                });

                // The node goes, and a node listens on its port for longer than the redial period:
                // `a`'s redial reaches it, or under the policy nothing does.
                world.close(b);
                world.until("a to see the node go", || transports(&a).is_empty());
                let b_quiet = opened(B_PORT, None, B_QUIET);
                let b_quiet_zid = z_info_zid(z_session_loan(&*b_quiet)).id;
                if crossing.is_none() {
                    world.for_ms(1500);
                    assert!(
                        transports(&b_quiet).is_empty() && transports(&a).is_empty(),
                        "{round}: a peer that does not redial dialled the node it lost again"
                    );
                } else {
                    world.until("a's redial to reach the node on the lost port", || {
                        transports(&a) == [b_quiet_zid] && transports(&b_quiet) == [a_zid]
                    });
                }
                // A round that crosses the dials holds them from here on, answering neither.
                let a_at = Streams::at(A_PORT);
                let dialled = streams.dials(a_index, &b_at).len();
                if crossing.is_some() {
                    streams.answer_dials(a_index, &b_at, Answers::Late);
                }
                world.close(b_quiet);
                world.until("a to see the quiet node go", || transports(&a).is_empty());

                // A node of a new zid takes the port and dials `a` at once.
                let b_index = streams.next_session();
                if crossing.is_some() {
                    streams.answer_dials(b_index, &a_at, Answers::Late);
                }
                let b_again = opened(B_PORT, Some(A_PORT), b_again_text);
                let b_again_zid = z_info_zid(z_session_loan(&*b_again)).id;
                assert_eq!(
                    b_again_zid[0], b_again_first,
                    "{round}: the restarted node opened on the id its config names"
                );
                let (heard_by_a, mut a_sub) = hearing(&a);
                let (heard_by_b, mut b_sub) = hearing(&b_again);

                if let Some(apart) = crossing {
                    let under_way = |from, at: &CStr| {
                        let dials = streams.dials(from, at);
                        dials.last().is_some_and(|dial| !dial.made)
                    };
                    world.until("the two dials to be under way", || {
                        under_way(a_index, &b_at) && under_way(b_index, &a_at)
                    });
                    let mut answers = [(a_index, &b_at), (b_index, &a_at)];
                    if apart < 0 {
                        answers.reverse();
                    }
                    let [(first, first_at), (second, second_at)] = answers;
                    // A message takes a turn to arrive: with none under way, what one session sends
                    // is read in the other's very next step, and no reservation meets another.
                    let turn = || {
                        world.turn();
                        streams.arrive();
                    };
                    streams.hold();
                    streams.answer_dials(first, first_at, Answers::AtOnce);
                    for _ in 0..apart.abs() {
                        turn();
                    }
                    streams.answer_dials(second, second_at, Answers::AtOnce);
                    for _ in 0..CROSSED {
                        turn();
                    }
                    streams.let_go();
                }

                // One transport each, and each names the OTHER node: a pair that closed both links
                // lists none, and one that kept a link its peer closed lists one that carries nothing.
                world.until("each session to list the other node", || {
                    transports(&a) == [b_again_zid] && transports(&b_again) == [a_zid]
                });
                // Past two periods of the redial: a pair that closed its link late reads one first
                // and none after.
                world.for_ms(2500);
                assert_eq!(
                    transports(&a),
                    [b_again_zid],
                    "{round}: the first session holds one transport and keeps it"
                );
                assert_eq!(
                    transports(&b_again),
                    [a_zid],
                    "{round}: the restarted session holds one transport and keeps it"
                );
                assert_eq!(
                    (
                        streams.dials(a_index, &b_at).len() - dialled,
                        streams.dials(b_index, &a_at).len()
                    ),
                    (usize::from(crossing.is_some()), 1),
                    "{round}: the dials each session made of the other: those that crossed, and \
                     none more, which a pair that closed both links would make"
                );

                put(&a, c"demo/to-b");
                put(&b_again, c"demo/to-a");
                world.until("each put to reach the other node", || {
                    heard_by_b.lock().unwrap().contains("demo/to-b")
                        && heard_by_a.lock().unwrap().contains("demo/to-a")
                });

                z_undeclare_subscriber(z_subscriber_move(&mut a_sub));
                z_undeclare_subscriber(z_subscriber_move(&mut b_sub));
                world.close(b_again);
                world.close(a);
            }
        }
    }
}

/// `Z_CONFIG_SESSION_ZID_KEY` is the id the session opens on, read as zenoh-pico's `z_open` reads
/// it (a UUID, its sixteen bytes in the order written), and a text that reader was not written
/// for fails the open and does not become an id nobody named.
#[test]
fn a_session_opens_on_the_zid_its_config_names_and_refuses_text_that_is_not_one() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs and sessions, each closed or never opened.
    unsafe {
        let named = c"01020304-0506-0708-090a-0b0c0d0e0f10";
        let session = open(&world, &streams, A_PORT, None, named, &[]).expect("the session opens");
        assert_eq!(
            z_info_zid(z_session_loan(&*session)).id,
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
            "the id is the UUID's bytes in the order written"
        );
        world.close(session);

        for text in [
            c"not-a-uuid",
            // Thirty-two digits and no dashes: pico's reader indexes past them.
            c"01020304050607080910111213141516",
            c"00000000-0000-0000-0000-000000000000",
        ] {
            assert_eq!(
                open(&world, &streams, A_PORT, None, text, &[]).err(),
                Some(Z_EINVAL),
                "{text:?} names no id, so the open fails"
            );
        }
    }
}

/// A peer whose dialled link ends with no Close, its stream cut under it as a node that goes
/// without a word cuts it, dials the node no more with nothing stated of its redial, as
/// zenoh-pico's peer: its read task drops a peer whose socket failed from its list
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `ztu->_peers = _z_transport_peer_unicast_slist_drop_element(ztu->_peers, prev_drop);`)
/// and only a client reopens (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `f._fut_fn = _z_client_reopen_task_fn;`). Under zenoh's own value, `immediate-backoff`, the
/// same peer dials the node again at once.
mod cut_without_close {
    use super::*;

    const A: &CStr = c"80000000-0000-0000-0000-000000000011";
    const B: &CStr = c"40000000-0000-0000-0000-000000000012";

    /// How many times a peer opened under `stated` dials a node, the link it opened once cut with
    /// no Close and the node left listening longer than the redial period (a second) and the first
    /// wait of the connect schedule; and how many links it holds then.
    unsafe fn dials_after_a_cut(stated: &[(&CStr, &CStr)]) -> (usize, u16) {
        let world = World::new();
        let streams = Streams::new();
        let b = open(&world, &streams, B_PORT, None, B, &[]).expect("the node opens");
        let a_index = streams.next_session();
        let a = open(&world, &streams, A_PORT, Some(B_PORT), A, stated).expect("the peer opens");
        world.until("the link", || {
            world.faces_up(&a) == 1 && world.faces_up(&b) == 1
        });
        let dials = || streams.dials(a_index, &Streams::at(B_PORT)).len();
        assert_eq!(dials(), 1, "CONTROL: the open dialled the node once");
        streams.lose();
        world.until("the peer to see its link end", || {
            world.faces_up(&a) == 0 || dials() > 1
        });
        world.for_ms(2500);
        let came = (dials(), world.faces_up(&a));
        world.close(a);
        world.close(b);
        came
    }

    /// Turned red by a peer given a redial with nothing stated (`Reconnect::of` reading
    /// `as-mode` past the mode), or by an end with no Close taken as a reason to dial again.
    #[test]
    fn a_peer_whose_link_is_cut_with_no_close_dials_the_node_no_more() {
        let _program = crate::programs::admit();
        // SAFETY: fresh configs and sessions, each closed before the test ends.
        let came = unsafe { dials_after_a_cut(&[]) };
        assert_eq!(came, (1, 0), "a peer dialled the node it lost again");
    }

    /// The CONTROL of the test above: under zenoh's value the same peer dials the node again, once,
    /// and holds the link. Turned red by `immediate-backoff` left unread for a peer.
    #[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
    #[test]
    fn a_peer_under_zenohs_reconnect_dials_a_node_cut_with_no_close_again() {
        let _program = crate::programs::admit();
        // SAFETY: fresh configs and sessions, each closed before the test ends.
        let came = unsafe { dials_after_a_cut(&[(c"reconnect", c"immediate-backoff")]) };
        assert_eq!(came, (2, 1), "the peer dialled the node again");
    }
}
