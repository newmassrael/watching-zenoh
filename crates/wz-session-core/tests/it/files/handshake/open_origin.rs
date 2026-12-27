// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The number an Open announces is the one the session's first frame carries: derived from the two
//! zids on the ring the Inits settled, whichever end writes the Open.

use super::world::{
    fixture_session_init_params, new_session_actions, LifecycleRecordingDriver, SetClock,
};
use std::sync::Arc;
use wz_session_core::ext_chain_role::ExtChainRole;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::initial_sn::derive_initial_sn;
use wz_session_core::policy::SnResolution;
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

/// Both ends announce the origin of their own zid and their peer's on the ring the Inits settled,
/// and the first frame of each channel carries it. The peer that dials states the narrowest ring,
/// so an end that kept its own would announce another number. Turned red by an Open that announces
/// what the session was made with, or a conduit left at another origin than the one announced.
#[test]
fn an_open_announces_the_origin_its_first_frames_carry() {
    let dialled = craft_initack_wire_with_caps(&[], 0x0A, 1024);
    let accepted = craft_initsyn_wire();
    for (is_ack, role, init, peer, resolution) in [
        (
            false,
            ExtChainRole::OpenSyn,
            &dialled,
            FIXTURE_LISTENER_ZID,
            2,
        ),
        (true, ExtChainRole::OpenAck, &accepted, FIXTURE_PEER_ZID, 0),
    ] {
        let mut params = fixture_session_init_params();
        params.seq_num_res = SnResolution::Bits32;
        params.initial_sn = 41;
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
        assert_eq!(open(), 41, "no peer to derive from yet");
        let facts = actions
            .handle_inbound(init)
            .expect("an Init reads")
            .control_facts();
        actions.admit_init(&facts);
        let mask = mask_from_res(resolution);
        let origin = to_wire(derive_initial_sn(&[0x01; 4], &peer, mask));
        assert_ne!(origin, 41, "CONTROL");
        assert_eq!(open(), origin);
        for reliable in [true, false] {
            let mask = actions.negotiated_sn_mask();
            let first = actions.next_outbound_frame_sn(Priority::DEFAULT, reliable, mask);
            assert_eq!(first, origin, "reliable {reliable}");
        }
    }
}
