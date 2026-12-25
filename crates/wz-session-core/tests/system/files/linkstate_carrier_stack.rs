// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What stack the link-state carrier takes, answered by the kernel: a thread of a stated stack
//! runs it or dies on the guard page.
#![cfg(all(feature = "alloc", feature = "codec-linkstate"))]

use sce_forge_runtime::codec::SceCursor;
use wz_codecs::lent::LinkstateList;
use wz_session_core::linkstate_oam::{
    build_linkstate_oam_owned, try_parse_linkstate_oam, LinkstateOam,
};
use wz_session_core::transport_profile::owned::{LinkstateListOwned, OamOwnedVariant};

/// The carrier's stack does not grow with the list a node stores: a full one (64 entries) is
/// parsed and rebuilt on a thread whose whole stack is one borrowed list's size, which holds all
/// 64 slots inline and moves by value. Both directions run on whatever task polls the routing
/// plane, a router's flood inside its accept loop's poll among them. Turned red, as an aborted
/// test process, by a carrier that makes the borrowed list in either direction.
///
/// The join ends: the thread runs the two calls and waits for nothing.
#[test]
fn the_carrier_runs_in_less_stack_than_one_borrowed_list() {
    // Each entry: no option, its psid, sequence number 0, no link.
    let list_wire: Vec<u8> = core::iter::once(64)
        .chain((0..64).flat_map(|psid| [0x00, psid, 0x00, 0x00]))
        .collect();
    let list = LinkstateListOwned::decode(&mut SceCursor::new(&list_wire)).expect("a full list");
    let oam = build_linkstate_oam_owned(&list).expect("a full list's message");
    let rebuilt = std::thread::Builder::new()
        .stack_size(core::mem::size_of::<LinkstateList<'_>>())
        .spawn(move || {
            let LinkstateOam::Decoded(list) = try_parse_linkstate_oam(&oam) else {
                panic!("a full list is a linkstate advertisement");
            };
            assert_eq!(list.link_states.len(), 64);
            build_linkstate_oam_owned(&list).expect("rebuild the full list")
        })
        .expect("spawn the carrier's thread")
        .join()
        .expect("the carrier runs inside one borrowed list's stack");
    match rebuilt.body {
        OamOwnedVariant::CodecZenohExtZbuf(zbuf) => {
            assert_eq!(zbuf.value.as_slice(), list_wire.as_slice());
        }
        other => panic!("a linkstate OAM carries a ZBuf body: {other:?}"),
    }
}
