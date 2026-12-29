// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The number an Open announces is the one the session's first frame carries, whichever end writes
//! the Open: 0, or derived from the two zids on the ring the Inits settled, as `open-initial-sn`
//! names it.

use super::world::{
    fixture_session_init_params, new_session_actions, LifecycleRecordingDriver, SetClock,
};
use std::sync::Arc;
use wz_session_core::ext_chain_role::ExtChainRole;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::initial_sn::derive_initial_sn;
use wz_session_core::policy::{OpenInitialSn, SnResolution};
use wz_session_core::qos::Priority;
use wz_session_core::sn::{mask_from_res, to_wire};
use wz_session_wire_fixtures::{
    craft_initack_wire_with_caps, craft_initsyn_wire, FIXTURE_LISTENER_ZID, FIXTURE_PEER_ZID,
};

/// The number `wire`, an Open, announces.
fn announced(wire: &[u8]) -> u64 {
    match parse_inbound(wire).expect("an Open reads") {
        InboundFrame::Open { body, .. } => body.initial_sn,
        other => panic!("no Open: {other:?}"),
    }
}

/// Under `open-initial-sn` = `zid-hash` both ends announce the origin of their own zid and their
/// peer's on the ring the Inits settled, and under `zero` both announce 0, whether or not the peer
/// is known; the first frame of each channel carries what was announced. The peer that dials states
/// the narrowest ring, so an end that kept its own would announce another number. Turned red by an
/// Open that announces what the session was made with where its policy names another, or a conduit
/// left at another origin than the one announced.
#[test]
fn an_open_announces_the_origin_its_first_frames_carry() {
    let dialled = craft_initack_wire_with_caps(&[], 0x0A, 1024);
    let accepted = craft_initsyn_wire();
    let ends = [
        (
            false,
            ExtChainRole::OpenSyn,
            &dialled,
            FIXTURE_LISTENER_ZID,
            2,
        ),
        (true, ExtChainRole::OpenAck, &accepted, FIXTURE_PEER_ZID, 0),
    ];
    for policy in [OpenInitialSn::Zero, OpenInitialSn::ZidHash] {
        for (is_ack, role, init, peer, resolution) in ends {
            let mask = mask_from_res(resolution);
            let (unknown, origin) = match policy {
                OpenInitialSn::Zero => (0, 0),
                OpenInitialSn::ZidHash => (41, to_wire(derive_initial_sn(&[0x01; 4], &peer, mask))),
            };
            let mut params = fixture_session_init_params();
            params.seq_num_res = SnResolution::Bits32;
            params.initial_sn = 41;
            let chosen = params.policy.select_open_initial_sn(policy);
            chosen.expect("the build holds both values");
            let actions = new_session_actions(
                Arc::new(LifecycleRecordingDriver::default()),
                params,
                SetClock::new(),
            )
            .expect("the heap has room");
            let open = || {
                let wire = actions.encode_open_with_role(is_ack, None, role);
                announced(&wire.expect("an Open encodes"))
            };
            assert_eq!(open(), unknown, "{policy:?}: no peer to derive from yet");
            let read = actions.handle_inbound(init).expect("an Init reads");
            actions.admit_init(&read.control_facts());
            assert_ne!(origin, 41, "CONTROL");
            assert_eq!(open(), origin, "{policy:?}");
            for reliable in [true, false] {
                let mask = actions.negotiated_sn_mask();
                let first = actions.next_outbound_frame_sn(Priority::DEFAULT, reliable, mask);
                assert_eq!(first, origin, "{policy:?}, reliable {reliable}");
            }
        }
    }
}
