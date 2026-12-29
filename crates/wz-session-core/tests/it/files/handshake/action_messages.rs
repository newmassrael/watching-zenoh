// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes each action of the unicast session machine writes, the actions called in a fixed order
//! with no machine over them. The expected bytes are packed here, by the rules of zenoh-pico's
//! `_z_init_encode`, `_z_open_encode` and `_z_close_encode`, and by none of the session's helpers,
//! so a change of the encoding is read as a difference.

use std::sync::Arc;

use wz_codecs::wire_const::PROTOCOL_VERSION;
use wz_session_core::close_reason::CloseReason;
use wz_session_core::extpatch::patch_of_entry;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::policy::SnResolution;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_actions::SessionActionsBinding;
use wz_session_core::session_fsm_unicast::SessionFsmUnicastActions;
use wz_session_core::session_init_params::SessionInitParams;

use super::world::{
    fixture_session_init_params, new_session_actions, Counting, LifecycleRecordingDriver, SetClock,
    TestRuntime,
};

/// That the InitAck `init_ack` answers patch level 0 as upstream does, with no patch entry, and
/// that its Z flag says whether any other entry follows.
fn assert_init_ack_carries_no_patch_entry(init_ack: &[u8]) {
    let InboundFrame::Init {
        is_ack: true,
        has_ext,
        extensions,
        ..
    } = parse_inbound(init_ack).expect("wz parses its own InitAck")
    else {
        panic!("the acceptor's reply is not an InitAck");
    };
    assert!(
        extensions.iter().all(|e| patch_of_entry(e).is_none()),
        "an acceptor that has been given no InitSyn negotiates 0, and level 0 \
         is answered with no patch entry"
    );
    assert_eq!(
        has_ext,
        !extensions.is_empty(),
        "the Z flag says whether a chain follows"
    );
}

/// The byte of an Init that holds its role and the length of its zid.
fn expected_init_cbyte(whatami: u8, zid_len: usize) -> u8 {
    let wire_whatami = (whatami >> 1) & 0x03;
    wire_whatami | (((zid_len as u8 - 1) & 0x0F) << 4)
}

fn expected_sn_res(seq_num_res: u8, req_id_res: u8) -> u8 {
    (seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)
}

/// The parameters the expected bytes are packed from, each field told apart from the others.
fn stated_params() -> SessionInitParams {
    SessionInitParams {
        zid: [0x10, 0x20, 0x30, 0x40].into(),
        seq_num_res: SnResolution::Bits64,
        req_id_res: 0x02,
        batch_size: 0xCAFE,
        lease_ms: 30_000,
        initial_sn: 0x42,
        cookie: vec![0xDE, 0xAD, 0xBE, 0xEF, 0x77],
        ..fixture_session_init_params()
    }
}

/// Every action that writes: the two Inits, the two Opens and the Close, byte by byte, the counts
/// of the rest, and the link opened and closed only where the holder carries the intents out. A
/// second binding's actions are its own session's.
#[test]
fn each_action_of_the_session_writes_its_message() {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let actions = new_session_actions(driver.clone(), stated_params(), SetClock::new())
        .expect("the heap has room");
    let mut binding =
        SessionActionsBinding::<TestRuntime, SetClock>::new(actions.clone(), Counting(0));

    binding.link_driver_open();
    binding.send_init_syn();
    binding.send_open_syn();
    binding.enable_rx_tx_regions();
    binding.start_lease_monitor();
    binding.start_keepalive_worker();
    // The keepalive's start arms its worker; the lease monitor runs while the session is
    // established, which this walk never is (its Close below is the link's). The counters
    // asserted below only record that the duties ran.
    assert!(
        !actions.link.lease_armed(),
        "no lease monitor runs outside Established"
    );
    assert!(
        actions.link.keepalive_armed(),
        "start_keepalive_worker arms the keepalive worker"
    );

    binding.set_close_reason_generic();
    binding.stop_keepalive_worker();
    binding.stop_lease_monitor();
    assert!(
        !actions.link.keepalive_armed(),
        "stop_keepalive_worker disarms the keepalive worker"
    );
    assert!(
        !actions.link.lease_armed(),
        "stop_lease_monitor disarms the lease monitor"
    );
    binding.send_close_frame_with_reason();
    binding.release_link();
    binding.free_pool_slots();

    binding.send_init_ack_with_cookie();
    binding.send_open_ack();

    binding.set_close_reason_to_self();
    assert_eq!(actions.close_reason(), Some(CloseReason::ConnectionToSelf));
    binding.set_close_reason_invalid();

    let trace = actions.trace_snapshot();
    assert_eq!(trace.link_driver_open, 1);
    assert_eq!(trace.send_init_syn, 1);
    assert_eq!(trace.send_open_syn, 1);
    assert_eq!(trace.send_init_ack_with_cookie, 1);
    assert_eq!(trace.send_open_ack, 1);
    assert_eq!(trace.send_close_frame_with_reason, 1);
    assert_eq!(trace.release_link, 1);
    assert_eq!(trace.enable_rx_tx_regions, 1);
    assert_eq!(trace.start_lease_monitor, 1);
    assert_eq!(trace.stop_lease_monitor, 1);
    assert_eq!(trace.start_keepalive_worker, 1);
    assert_eq!(trace.stop_keepalive_worker, 1);
    assert_eq!(trace.free_pool_slots, 1);
    assert_eq!(trace.set_close_reason_count, 3);
    assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));

    // The open and the close are intents the actions recorded; the holder carries them out.
    assert_eq!(
        driver.snapshot().opens,
        0,
        "an action does no I/O of the link"
    );
    binding.carry_link_intents();
    let snap = driver.snapshot();
    assert_eq!(snap.opens, 1);
    assert_eq!(snap.closes, 1);
    assert_eq!(snap.sends.len(), 5, "5 outbound sends in step 1-3");

    let params = stated_params();

    let init_cbyte = expected_init_cbyte(params.whatami.to_api(), params.zid.len());
    let init_sn_res = expected_sn_res(params.seq_num_res.wire_code(), params.req_id_res);

    // InitSyn: header, version, cbyte, zid, resolutions, batch size and the one entry of the
    // patch level this build speaks.
    let init_syn_flags = 0x40u8 | 0x80u8; // FLAG_T_INIT_S | FLAG_T_Z
    let mut expected_init_syn = Vec::new();
    expected_init_syn.push(init_syn_flags | 0x01 /* T_MID_INIT */);
    expected_init_syn.push(PROTOCOL_VERSION);
    expected_init_syn.push(init_cbyte);
    expected_init_syn.extend_from_slice(&params.zid);
    expected_init_syn.push(init_sn_res);
    expected_init_syn.push((params.batch_size & 0xFF) as u8);
    expected_init_syn.push((params.batch_size >> 8) as u8);
    // The last entry of its chain, so its header states no more follow.
    expected_init_syn.push(0x07 | 0x20 /* INIT_PATCH | ENC_ZINT */);
    expected_init_syn.push(0x01 /* VLE(_Z_CURRENT_PATCH) */);
    assert_eq!(
        snap.sends[0].0, expected_init_syn,
        "send_init_syn wire bytes drift",
    );
    assert_eq!(snap.sends[0].1, Reliability::Reliable);

    // OpenSyn: a lease of whole seconds is stated in seconds (T), and the cookie is echoed.
    let open_syn_flags = 0x40u8; // FLAG_T_OPEN_T
    let open_syn = &snap.sends[1].0;
    assert_eq!(open_syn[0], open_syn_flags | 0x02 /* T_MID_OPEN */);
    assert!(
        open_syn
            .windows(params.cookie.len())
            .any(|w| w == params.cookie.as_slice()),
        "OpenSyn body must contain the cookie payload"
    );

    // Close: generic, of the link and not the session, which no handshake established (zenoh's
    // rule for every Close before the establishment).
    let expected_close = vec![0x03 /* T_MID_CLOSE, S clear */, 0x00 /* reason */];
    assert_eq!(snap.sends[2].0, expected_close, "Close wire bytes drift");

    // InitAck: the chain it carries is read below, and its Z flag against it.
    let init_ack_flags = 0x40u8 | 0x20u8; // S | A
    let init_ack = &snap.sends[3].0;
    assert_eq!(
        init_ack[0] & !0x80u8,
        init_ack_flags | 0x01 /* T_MID_INIT */
    );
    assert!(
        init_ack
            .windows(params.cookie.len())
            .any(|w| w == params.cookie.as_slice()),
        "InitAck body must contain the cookie payload"
    );
    // The dialling end states its own level; the accepting end answers the smaller of the two,
    // and one that read no InitSyn answers 0, which is written as no entry.
    assert_init_ack_carries_no_patch_entry(init_ack);

    // OpenAck — flags=T|A, no cookie.
    let open_ack_flags = 0x40u8 | 0x20u8; // T | A
    let open_ack = &snap.sends[4].0;
    assert_eq!(open_ack[0], open_ack_flags | 0x02 /* T_MID_OPEN */);
    assert!(
        !open_ack
            .windows(params.cookie.len())
            .any(|w| w == params.cookie.as_slice()),
        "OpenAck body must NOT contain the cookie payload"
    );

    let second_driver = Arc::new(LifecycleRecordingDriver::default());
    let second_actions = new_session_actions(
        second_driver,
        fixture_session_init_params(),
        SetClock::new(),
    )
    .expect("the heap has room");
    let mut second_binding =
        SessionActionsBinding::<TestRuntime, SetClock>::new(second_actions.clone(), Counting(0));
    second_binding.link_driver_open();
    let second_trace = second_actions.trace_snapshot();
    assert_eq!(
        second_trace.link_driver_open, 1,
        "an action of the second binding is its own session's"
    );
    let first_trace_after = actions.trace_snapshot();
    assert_eq!(first_trace_after.link_driver_open, 1, "and not the first's");
}
