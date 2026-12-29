// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A fragment read off the wire (`parse_inbound`) and its chain rejoined by the table the receive
//! stages chains in (`ReassemblyDispatcher`), the bytes written by hand.

use wz_session_core::extfragment::FragmentMarkers;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::qos::Priority;
use wz_session_core::reassembly_dispatch::{Fragment, ReassemblyConfig, ReassemblyDispatcher};
use wz_session_core::sn::mask_from_res;
use wz_session_wire_fixtures::craft_fragment_wire;

/// `parse_inbound` decodes the transport-header R/M bits, the VLE sn, and
/// the tail payload into `InboundFrame::Fragment`.
#[test]
fn a_fragment_reads_as_its_channel_its_number_and_its_part() {
    let wire = craft_fragment_wire(true, true, 7, b"chunk0");
    let frame = parse_inbound(&wire).expect("parse fragment frame");
    let InboundFrame::Fragment {
        reliable,
        more,
        sn,
        payload,
        ..
    } = frame
    else {
        panic!("expected InboundFrame::Fragment");
    };
    assert!(reliable);
    assert!(more);
    assert_eq!(sn, 7);
    assert_eq!(payload, b"chunk0");
}

/// A best-effort fragment clears the R bit; a final fragment clears the M
/// bit — the two header discriminators are independent.
#[test]
fn a_best_effort_last_fragment_clears_both_marks() {
    let wire = craft_fragment_wire(false, false, 3, b"end");
    let frame = parse_inbound(&wire).expect("parse fragment frame");
    let InboundFrame::Fragment {
        reliable,
        more,
        sn,
        payload,
        ..
    } = frame
    else {
        panic!("expected InboundFrame::Fragment");
    };
    assert!(!reliable);
    assert!(!more);
    assert_eq!(sn, 3);
    assert_eq!(payload, b"end");
}

/// The bodies of a chain of two are joined in the order of their numbers.
#[test]
fn a_chain_of_two_fragments_read_off_the_wire_is_rejoined() {
    let mut d: ReassemblyDispatcher<4, 256> =
        ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
    let zid: &[u8] = &[0x01; 16];

    let f0 = craft_fragment_wire(true, true, 10, b"hello ");
    let f1 = craft_fragment_wire(true, false, 11, b"world");

    let mut reassembled: Option<Vec<u8>> = None;
    for wire in [&f0, &f1] {
        let frame = parse_inbound(wire).expect("parse fragment frame");
        let InboundFrame::Fragment {
            reliable,
            sn,
            more,
            payload,
            markers,
            ..
        } = frame
        else {
            panic!("expected InboundFrame::Fragment");
        };
        // A fragment with no extension marks no end of its chain, and the table here asks for
        // none, as a peer of patch level 0 is read.
        assert_eq!(markers, FragmentMarkers::NONE);
        d.ingest(
            Fragment {
                peer_key: zid,
                reliable,
                sn,
                more: u8::from(more),
                payload: &payload,
                priority: Priority::DEFAULT,
                markers,
            },
            mask_from_res(0x02),
            0,
            |msg| reassembled = Some(msg.to_vec()),
        );
    }

    assert_eq!(reassembled.as_deref(), Some(&b"hello world"[..]));
}
