// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many nodes one group's member table takes, and what a session does with the node past them:
//! every node the table has a row for is heard, on a host as many as a group of any size there is
//! has, and one more is said in the log by the limit it was past, and heard once a member leaves.
//! And how many members' messages rejoin from fragments at once.

use std::sync::Arc;

use wz_session_core::frame_encode::{build_fragment_wire, encode_frame_with_push};
use wz_session_core::multicast_join::encode_join;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::push_build::build_push_literal;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};

use super::group_said::subscribe;
#[cfg(feature = "host-pages")]
use super::group_stack::capped_config;
use super::group_stack::{member_config, Network, Turns, GROUP};
use super::group_wire::{hand_in_from, params};

/// The seed of every world here: one session is stepped, and what it is handed is the test's.
const SEED: u64 = 0x33_9a0b;

/// The key every node puts on.
const KEY: &str = "demo/members/a";

/// Where node `node`'s datagrams come from.
fn from(node: usize) -> String {
    let [high, low] = u16::try_from(node)
        .expect("a node of the test")
        .to_be_bytes();
    format!("udp/10.1.{high}.{low}:7447")
}

/// Node `node`'s beacon, which says its first frame is numbered 0, with a lease past the test.
fn beacon(node: usize) -> Vec<u8> {
    let number = u16::try_from(node)
        .expect("a node of the test")
        .to_be_bytes();
    let params = MulticastParams {
        zid: SessionZid::new(&[7, number[0], number[1], 7]).expect("four bytes"),
        lease_ms: 10_000_000,
        ..params(1)
    };
    encode_join(
        &params,
        &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
    )
}

/// What node `node` puts: its number.
fn number(node: usize) -> Vec<u8> {
    node.to_be_bytes().to_vec()
}

/// Node `node`'s beacon and its put behind it, in one datagram.
#[cfg(any(feature = "host-pages", feature = "query"))]
fn beacon_and_put(node: usize) -> Vec<u8> {
    let push = build_push_literal(KEY, &number(node)).expect("a put");
    let mut datagram = beacon(node);
    datagram.extend_from_slice(&encode_frame_with_push(0, push, true));
    datagram
}

/// What the open of a session joined to a group makes resident of its arena, and what one node, then
/// thirty-two, add as they are heard: the pages of the rows a member may take are written as it takes
/// them. Read with `--ignored --nocapture`.
#[cfg(all(
    feature = "host-pages",
    any(target_os = "linux", target_os = "android")
))]
#[test]
#[ignore = "a measurement: prints the pages a joined session's arena holds"]
fn print_the_pages_a_joined_group_holds() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_sync::pages;

    /// The host's fresh pages, keeping where the block they gave lies.
    struct Recorded([AtomicUsize; 2]);
    impl crate::arena::ArenaMemory for Recorded {
        fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
            let base = crate::arena::HostPages.reserve(layout)?;
            self.0[0].store(base.as_ptr() as usize, Ordering::SeqCst);
            self.0[1].store(layout.size(), Ordering::SeqCst);
            Some(base)
        }

        fn reserves_zeroed(&self) -> bool {
            true
        }

        unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
            // SAFETY: the caller's contract, handed on.
            unsafe { crate::arena::HostPages.release(base, layout) }
        }
    }
    static MEMORY: Recorded = Recorded([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let held = |when: &str| {
        let [base, bytes] = [0, 1].map(|at| MEMORY.0[at].load(Ordering::SeqCst));
        let whole = bytes.next_multiple_of(pages::page_bytes());
        let base = core::ptr::NonNull::new(base as *mut u8).expect("the session's block");
        let resident = pages::resident_bytes(base, whole).expect("the system states it");
        println!(
            "{when}: {} pages, {} KiB of {} KiB reserved",
            resident / pages::page_bytes(),
            resident / 1024,
            bytes / 1024
        );
    };

    let turns = Turns::new(SEED);
    let network = Arc::new(Network::default());
    let session = turns
        .open_over(
            &network,
            1,
            member_config(1, GROUP),
            crate::arena::OpenStorage {
                memory: crate::arena::AnyMemory::of(&MEMORY),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .expect("the member joins");
    held("opened");
    let heard = subscribe(&session, KEY);
    turns.turn();
    held("subscribed");
    for nodes in [1, 32] {
        let next = heard.lock().unwrap().len();
        for node in next..nodes {
            hand_in_from(&network, 1, &from(node), &beacon_and_put(node));
            turns.for_ms(20);
        }
        let nodes = heard.lock().unwrap().len();
        held(&format!("{nodes} nodes heard"));
    }
}

/// The nodes of a group past the rows of a microcontroller's image are each heard where the session
/// lies in the host's pages, as zenoh-pico, which lists a node as it comes, hears each. Where the
/// table grows with the peers, a group is held to the rows made with it unless it states its cap, as
/// this one then does. Turned red by a member table of an image's rows on a host.
#[cfg(feature = "host-pages")]
#[test]
fn every_node_of_a_group_of_a_hundred_is_heard() {
    const NODES: usize = 100;
    let grows = <crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::GROWS;
    let turns = Turns::new(SEED);
    let network = Arc::new(Network::default());
    let session = turns
        .open(&network, 1, capped_config(1, GROUP, grows.then_some(NODES)))
        .expect("the member joins");
    let heard = subscribe(&session, KEY);
    for node in 0..NODES {
        hand_in_from(&network, 1, &from(node), &beacon_and_put(node));
        turns.for_ms(20);
    }
    let heard = heard.lock().unwrap().clone();
    let every: Vec<Vec<u8>> = (0..NODES).map(number).collect();
    assert_eq!(heard.len(), every.len(), "nodes heard");
    assert_eq!(heard, every);
}

/// As many nodes as the group's member table has rows for are each heard. One more is turned away and
/// the log says so, once however often it announces itself again before the next doubling, by the limit
/// it was past and the node's id; and once a member leaves it is heard. Turned red by a table of fewer
/// rows than the build's limit, or by a node dropped with nothing said.
#[cfg(feature = "query")]
#[test]
fn a_node_past_the_member_table_is_told_in_the_log_until_a_member_leaves() {
    use super::warnings;
    use wz_session_core::handshake_encode::encode_multicast_close_into_slice;

    const ROWS: usize = crate::arena::GROUP_MEMBERS;
    if <crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::GROWS {
        // The group states no cap past the rows made with the table, which the build's limit is not.
        return;
    }
    warnings::keep();
    let turns = Turns::new(SEED);
    let network = Arc::new(Network::default());
    let session = turns
        .open(&network, 1, member_config(1, GROUP))
        .expect("the member joins");
    let heard = subscribe(&session, KEY);
    for node in 0..ROWS {
        hand_in_from(&network, 1, &from(node), &beacon_and_put(node));
        turns.turn();
    }
    turns.until("every node with a row", || {
        heard.lock().unwrap().len() == ROWS
    });
    assert_eq!(warnings::take(), [""; 0], "CONTROL: every node has a row");

    for _ in 0..3 {
        hand_in_from(&network, 1, &from(ROWS), &beacon_and_put(ROWS));
        turns.for_ms(20);
    }
    assert_eq!(heard.lock().unwrap().len(), ROWS, "no row for one more");
    let told = warnings::take();
    assert_eq!(told.len(), 2, "the first and the doubling: {told:?}");
    let [high, low] = u16::try_from(ROWS)
        .expect("a node of the test")
        .to_be_bytes();
    for named in [
        "MAX_GROUP_MEMBERS".to_owned(),
        format!("group {GROUP}: turned away node 7{low:02x}{high:02x}07,"),
    ] {
        assert!(told[0].contains(&named), "{named} in {told:?}");
    }

    let mut close = [0u8; 8];
    let len = encode_multicast_close_into_slice(&mut close).expect("a close");
    hand_in_from(&network, 1, &from(0), &close[..len]);
    turns.for_ms(20);
    hand_in_from(&network, 1, &from(ROWS), &beacon_and_put(ROWS));
    turns.until("the node turned away", || {
        heard.lock().unwrap().last() == Some(&number(ROWS))
    });
    assert_eq!(warnings::take(), [""; 0]);
}

/// The messages of several members, each cut into fragments that come between one another's, all
/// rejoin, as zenoh-pico's member entries each hold a buffer of their own. Turned red by a group
/// whose members share the buffers of one.
#[test]
fn the_fragments_of_several_members_rejoin_beside_one_another() {
    const MEMBERS: usize = 8;
    let turns = Turns::new(SEED);
    let network = Arc::new(Network::default());
    let session = turns
        .open(&network, 1, member_config(1, GROUP))
        .expect("the member joins");
    let heard = subscribe(&session, KEY);
    let halves: Vec<[Vec<u8>; 2]> = (0..MEMBERS)
        .map(|node| {
            let push = build_push_literal(KEY, &number(node)).expect("a put");
            let frame = encode_frame_with_push(0, push, true);
            // The frame's one record: what follows its header and its number, a byte each.
            let record = &frame[2..];
            let (first, last) = record.split_at(record.len() / 2);
            [
                build_fragment_wire(0, first, true, true, true, false, None),
                build_fragment_wire(1, last, true, false, false, false, None),
            ]
        })
        .collect();
    for node in 0..MEMBERS {
        hand_in_from(&network, 1, &from(node), &beacon(node));
        turns.for_ms(20);
    }
    for half in 0..2 {
        for (node, halves) in halves.iter().enumerate() {
            hand_in_from(&network, 1, &from(node), &halves[half]);
            turns.for_ms(20);
        }
    }
    let every: Vec<Vec<u8>> = (0..MEMBERS).map(number).collect();
    assert_eq!(*heard.lock().unwrap(), every);
}
