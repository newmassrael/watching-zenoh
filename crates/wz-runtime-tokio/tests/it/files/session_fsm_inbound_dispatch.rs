// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R69b integration test — drives the Initiator path through a real
//! `SessionFsmUnicastMachine`, then routes a wire-equivalent
//! InitAck through `parse_inbound + inbound_to_fsm_event` to advance
//! the FSM from `Opening` to `GotInitAck`. Closes the loop opened
//! by R68a (inbound parse) + R68c (ext decode): the parsed inbound
//! event now actually advances the session FSM, not just the
//! `inbound_cookie` slot.
//!
//! Path under test:
//!   `Init ─(outbound.start)→ LinkOpening
//!         ─(link.opened)→ Opening (SentInitSyn substate)
//!         ─(init_ack.received)→ GotInitAck`
//!
//! The InitAck event is NOT raised directly — it flows through:
//!   1. `parse_inbound(wire_bytes)` decodes the transport header +
//!      InitBody.
//!   2. `SessionLinkActions::handle_inbound` populates
//!      `inbound_cookie` with the InitAck cookie field.
//!   3. `inbound_to_fsm_event(&frame)` projects the typed event
//!      variant.
//!   4. `engine.process_event(event)` advances the FSM.

use std::sync::{Arc, Mutex};

use wz_runtime_core::TimeSource;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{SessionFsmUnicastEvent, SessionFsmUnicastState};
use wz_runtime_tokio::session_glue::{
    inbound_to_fsm_event, new_session_actions, new_session_engine, BoxedLinkDriver, LinkSendOutcome,
};
use wz_runtime_tokio::Reliability;
use wz_runtime_tokio_test_support::fixture_session_init_params;
// R311it — craft_initack_wire comes from the shared no_std SSOT (was
// copy-pasted here and in session_fsm_driver_loop.rs). The r86 tests below
// hand-roll their own one-off InitSyn/InitAck wires with literal bytes
// (distinct zids for the capture assertions), so they stay self-contained.
use wz_session_wire_fixtures::craft_initack_wire;

#[derive(Default)]
struct NoopDriver {
    _state: Mutex<()>,
}

impl BoxedLinkDriver for NoopDriver {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

#[test]
fn inbound_initack_routes_through_parser_to_fsm_advancing_state() {
    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let actions = new_session_actions(driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");

    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Init);

    // Init → LinkOpening (outbound start).
    engine.process_event(SessionFsmUnicastEvent::OutboundStart);
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::LinkOpening
    );

    // LinkOpening → Opening / SentInitSyn (link opened by driver).
    engine.process_event(SessionFsmUnicastEvent::LinkOpened);
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::SentInitSyn,
        "link.opened must compound-enter Opening → SentInitSyn"
    );

    // Stage the peer-supplied cookie inside the wire bytes. R68a's
    // handle_inbound capture path populates inbound_cookie with this.
    let peer_cookie = vec![0xCA, 0xFE, 0xBA, 0xBE, 0x11, 0x22, 0x33, 0x44];
    let wire = craft_initack_wire(&peer_cookie);

    // R69b — route the inbound bytes through the parser + projector.
    let frame = actions
        .handle_inbound(&wire)
        .expect("handle_inbound on synthetic InitAck");
    actions.admit_init(&frame.control_facts());
    let event = inbound_to_fsm_event(&frame)
        .expect("InitAck must project to a typed FSM event (non-KeepAlive)");
    assert_eq!(
        event,
        SessionFsmUnicastEvent::InitAckReceived,
        "InitAck frame must project to InitAckReceived"
    );

    engine.process_event(event);
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::GotInitAck,
        "init_ack.received from inbound parser must advance FSM to GotInitAck"
    );

    // R68a cookie capture invariant — the cookie bytes from the
    // synthetic wire surface in `inbound_cookie` for the next
    // OpenSyn outbound to echo per RFC §5.M.
    let captured = actions.fact_inbound_cookie(|slot| slot.clone());
    assert_eq!(
        captured.as_deref(),
        Some(peer_cookie.as_slice()),
        "inbound parser must populate inbound_cookie with peer's bytes"
    );
}

/// R311kb — the initiator adopts the InitAck's sizing caps: handle_inbound
/// on an InitAck populates `inbound_peer_init_caps` (previously only the
/// Accepting side's InitSyn arm captured), so `negotiated_sn_mask` tightens
/// from the own advertisement to the acceptor's final value — the ring the
/// TX mint and the reassembly continuation gate both resolve.
#[test]
fn r311kb_initack_capture_tightens_negotiated_sn_mask() {
    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let mut params = fixture_session_init_params();
    params.seq_num_res = wz_session_core::policy::SnResolution::Bits32; // own advertisement: 28-bit ring
    let actions = new_session_actions(driver, params, TokioTime::new()).expect("the heap has room");

    assert_eq!(
        actions.negotiated_sn_mask(),
        wz_session_core::sn::mask_from_res(2),
        "before any peer caps arrive the own advertisement applies"
    );

    // The fixture InitAck carries sn_res byte 0x00 (seq_num_res = 0,
    // 7-bit ring) — the acceptor's stricter final value.
    let wire = craft_initack_wire(&[0xCA, 0xFE]);
    actions.admit_init(
        &actions
            .handle_inbound(&wire)
            .expect("handle_inbound on synthetic InitAck")
            .control_facts(),
    );

    assert_eq!(
        actions.negotiated_sn_mask(),
        wz_session_core::sn::mask_from_res(0),
        "the InitAck caps capture must tighten the negotiated SN ring"
    );
}

#[test]
fn inbound_to_fsm_event_covers_every_inbound_variant() {
    use wz_codecs::close::Close;
    use wz_codecs::init_body::InitBody;
    use wz_codecs::open_body::OpenBody;
    use wz_runtime_tokio::session_glue::InboundFrame;
    use wz_session_core::transport_profile::HandshakeStorage;

    let init_syn = InboundFrame::Init {
        is_ack: false,
        has_ext: false,
        body: InitBody::default().try_into_owned().unwrap(),
        extensions: Vec::new(),
    };
    assert_eq!(
        inbound_to_fsm_event(&init_syn),
        Some(SessionFsmUnicastEvent::InitSynReceived)
    );

    let init_ack = InboundFrame::Init {
        is_ack: true,
        has_ext: false,
        body: InitBody::default().try_into_owned().unwrap(),
        extensions: Vec::new(),
    };
    assert_eq!(
        inbound_to_fsm_event(&init_ack),
        Some(SessionFsmUnicastEvent::InitAckReceived)
    );

    let open_syn = InboundFrame::Open {
        is_ack: false,
        has_ext: false,
        body: OpenBody::default()
            .try_into_owned_in::<HandshakeStorage>()
            .unwrap(),
        extensions: Vec::new(),
    };
    assert_eq!(
        inbound_to_fsm_event(&open_syn),
        Some(SessionFsmUnicastEvent::OpenSynReceived)
    );

    let open_ack = InboundFrame::Open {
        is_ack: true,
        has_ext: false,
        body: OpenBody::default()
            .try_into_owned_in::<HandshakeStorage>()
            .unwrap(),
        extensions: Vec::new(),
    };
    assert_eq!(
        inbound_to_fsm_event(&open_ack),
        Some(SessionFsmUnicastEvent::OpenAckReceived)
    );

    // R311y839 — BOTH scopes of a peer Close reach the link's FSM as
    // `PeerClose`: the link the Close arrived on ends either way. What the scope
    // changes is the links beside it, which this projection cannot see: a
    // `session: true` on an established session deletes the whole transport,
    // and the drive loop tells the session so
    // (`SessionLinkActions::peer_deleted_transport`), whose other links then
    // end as on a peer Close.
    for session in [false, true] {
        let close = InboundFrame::Close {
            reason: Close::default().reason,
            session,
            has_ext: false,
            extensions: Vec::new(),
        };
        assert_eq!(
            inbound_to_fsm_event(&close),
            Some(SessionFsmUnicastEvent::PeerClose),
            "a peer Close drives the link's FSM to Closing at either scope \
             (session={session})",
        );
    }

    let keep_alive = InboundFrame::KeepAlive {
        has_ext: false,
        extensions: Vec::new(),
    };
    assert_eq!(
        inbound_to_fsm_event(&keep_alive),
        None,
        "KeepAlive is a side-effect signal, not an FSM transition"
    );

    let frame = InboundFrame::Frame {
        reliable: true,
        sn: 0,
        payload: Vec::new().into(),
        has_ext: false,
        extensions: Vec::new(),
        priority: wz_runtime_tokio::session_glue::Priority::DEFAULT,
    };
    assert_eq!(
        inbound_to_fsm_event(&frame),
        None,
        "Frame payload routes to application dispatch, not FSM transition"
    );

    let unknown = InboundFrame::Unknown { mid: 0x1F };
    assert_eq!(
        inbound_to_fsm_event(&unknown),
        Some(SessionFsmUnicastEvent::FramingError)
    );
}

#[test]
fn parse_inbound_decodes_frame_with_sn_and_payload() {
    use wz_runtime_tokio::session_glue::{parse_inbound, InboundFrame};

    // MID=0x05 (T_MID_FRAME) | R flag (0x20) = 0x25.
    // sn=1 (VLE single byte: 0x01), payload=[0xCA, 0xFE].
    let wire = [0x25u8, 0x01, 0xCA, 0xFE];
    let frame = parse_inbound(&wire).expect("Frame wire parses");
    match frame {
        InboundFrame::Frame {
            reliable,
            sn,
            payload,
            has_ext,
            extensions,
            ..
        } => {
            assert!(reliable, "FLAG_T_FRAME_R must surface as reliable=true");
            assert_eq!(sn, 1);
            assert_eq!(payload, vec![0xCA, 0xFE]);
            assert!(!has_ext);
            assert!(extensions.is_empty());
        }
        _ => panic!("expected Frame variant"),
    }
}

#[test]
fn parse_inbound_decodes_best_effort_frame_with_large_sn() {
    use wz_runtime_tokio::session_glue::{parse_inbound, InboundFrame};

    // MID=0x05, no R flag → best-effort. sn=128 (VLE 2 bytes:
    // 0x80, 0x01), payload empty.
    let wire = [0x05u8, 0x80, 0x01];
    let frame = parse_inbound(&wire).expect("best-effort Frame parses");
    match frame {
        InboundFrame::Frame {
            reliable,
            sn,
            payload,
            ..
        } => {
            assert!(!reliable);
            assert_eq!(sn, 128, "2-byte VLE boundary value");
            assert!(payload.is_empty());
        }
        _ => panic!("expected Frame variant"),
    }
}

#[test]
fn parse_inbound_decodes_keep_alive_frame() {
    use wz_runtime_tokio::session_glue::{parse_inbound, InboundFrame};

    // MID=0x04 (T_MID_KEEP_ALIVE), no flags set, body is zero bytes.
    let wire = [0x04u8];
    let frame = parse_inbound(&wire).expect("parse_inbound on KeepAlive wire");
    match frame {
        InboundFrame::KeepAlive {
            has_ext,
            extensions,
        } => {
            assert!(!has_ext);
            assert!(extensions.is_empty());
        }
        _ => panic!("expected KeepAlive variant"),
    }
}

#[test]
fn handle_inbound_keepalive_updates_last_inbound_at() {
    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let actions = new_session_actions(driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");

    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "slot starts empty"
    );

    // R294 — keepalive stamp is now `u64` ms since the actions'
    // shared monotonic clock; sample the clock either side of the
    // call so the stamp must lie within the window.
    let pre = actions.clock.now_monotonic_ms();
    let _ = actions
        .handle_inbound(&[0x04])
        .expect("KeepAlive wire parses");
    let post = actions.clock.now_monotonic_ms();

    let stamp = actions
        .link
        .fact_last_inbound_at(|slot| *slot)
        .expect("KeepAlive must populate the timestamp slot");
    assert!(
        stamp >= pre && stamp <= post,
        "captured timestamp must lie within the handle_inbound call window"
    );
}

/// R311y545 — this test used to be
/// `handle_inbound_non_keepalive_does_not_touch_keepalive_slot`, and it
/// asserted a property the code has not had since R311la.
///
/// ## It was both WRONG and VACUOUS, and the two are the same fact
///
/// R311la moved the RX-activity stamp out of the KeepAlive arm and onto EVERY
/// successfully decoded transport message, for zenoh-pico `_received` parity
/// (`unicast/rx.c:88` sets the flag per decoded message, and the lease expires
/// only when nothing arrived in the window). The reason is live: R311kx's TX
/// suppression guarantees a busy peer sends no KeepAlives, so a data-only peer
/// was being expired after one lease window. `session_actions.rs:3270` is the
/// unconditional stamp.
///
/// The old test seeded the slot with `now_monotonic_ms()` and asserted the slot
/// still held that value afterwards. The production code overwrites it with
/// `now_monotonic_ms()` — so the assertion held whenever the clock had not
/// ticked between the two calls, which is almost always, and failed when a
/// millisecond happened to elapse. It read GREEN for the same reason it was
/// WRONG: the two values it compared were the same number by coincidence, not
/// by the property it named. Measured at 0/20 in isolation and 0/20 for the
/// whole binary; it surfaced once inside a full Layer C1 run.
///
/// The replacement seeds a SENTINEL the monotonic clock cannot produce, so the
/// assertion discriminates whether or not the clock ticks, and asserts the
/// stamp lands inside the call window — the same shape the KeepAlive sibling
/// above uses.
#[test]
fn handle_inbound_stamps_rx_activity_for_a_non_keepalive_frame() {
    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let actions = new_session_actions(driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");

    // A value the monotonic clock cannot return, so "unchanged" and "restamped
    // with an equal value" are distinguishable. The old seed was the clock's
    // own reading, which made them the same number.
    const SENTINEL: u64 = u64::MAX;
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(SENTINEL));

    // Drive an InitAck wire through handle_inbound (R68a path).
    let cookie = vec![0xAB, 0xCD];
    let wire = craft_initack_wire(&cookie);
    let pre = actions.clock.now_monotonic_ms();
    actions.admit_init(
        &actions
            .handle_inbound(&wire)
            .expect("InitAck parses")
            .control_facts(),
    );
    let post = actions.clock.now_monotonic_ms();

    let after = actions
        .link
        .fact_last_inbound_at(|slot| *slot)
        .expect("the slot stays populated");
    assert_ne!(
        after, SENTINEL,
        "R311la: a non-KeepAlive frame must ALSO stamp the RX-activity slot \
         (zenoh-pico `_received` parity), or a data-only peer is expired after \
         one lease window"
    );
    assert!(
        after >= pre && after <= post,
        "the restamp must lie within the handle_inbound call window: \
         got {after}, window {pre}..={post}"
    );
}

// ─────────────── R74 parse_frame_payload application-layer batch ──────────

#[test]
fn parse_frame_payload_empty_returns_empty_batch() {
    use wz_runtime_tokio::session_glue::parse_frame_payload;

    let parsed = parse_frame_payload(&[]).expect("empty payload parses");
    assert!(
        parsed.is_empty(),
        "empty payload yields an empty batch (no records)"
    );
}

#[cfg(all(
    feature = "codec-request",
    feature = "codec-push",
    feature = "codec-response-final",
    feature = "codec-response",
    feature = "codec-declare"
))]
#[test]
fn parse_frame_payload_unknown_mid_absorbs_remainder() {
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // 0x00 = synthetic network MID outside the {0x19..0x1F} typed set
    // (post-R115 the authored catalog covers all 7 wz-spec network
    // MIDs: INTEREST / RESPONSE_FINAL / RESPONSE / REQUEST / PUSH /
    // DECLARE / OAM). The pre-R115 fixture used 0x1E (DECLARE) because
    // it was the last un-typed network MID; the R110+R115 catalog
    // completion forced this refactor to a synthetic out-of-range
    // value so the Unknown coverage stays meaningful.
    let bytes = [0x00, 0xAB, 0xCD, 0xEF];
    let parsed = parse_frame_payload(&bytes).expect("unknown MID absorbs as Unknown");
    assert_eq!(parsed.len(), 1, "single Unknown record");
    match &parsed[0] {
        NetworkMessage::Unknown { mid, body } => {
            assert_eq!(*mid, 0x00, "header low 5 bits = network MID");
            assert_eq!(
                body.as_slice(),
                &bytes,
                "Unknown.body absorbs the entire remaining payload including header"
            );
        }
        NetworkMessage::Request(_)
        | NetworkMessage::Push(_)
        | NetworkMessage::ResponseFinal(_)
        | NetworkMessage::Oam(_)
        | NetworkMessage::Interest(_)
        | NetworkMessage::Response(_)
        | NetworkMessage::Declare(_) => {
            panic!("expected Unknown, got typed variant")
        }
    }
}

#[cfg(feature = "codec-request")]
#[test]
fn parse_frame_payload_dispatches_request_mid_to_request_decoder() {
    use wz_codecs::lent::Request;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R88 — exact byte-count round-trip Request envelope using plain
    // `Request::default()`. Pre-R88 this test required explicit
    // construction with `RequestVariant::Default { tag: 0, body:
    // Query::default() }` to work around a codegen Default-arm
    // self-inconsistency (R82 carry / R87 documentation). The SCE
    // vendor pin bump to 189bf7f4 landed RFC variant-default-uniformity:
    //   - `<sce:arm value="0x03" type="codec_zenoh_query" default="true"/>`
    //     in request.scxml marks Query as the declared default arm
    //   - `<sce:flag name="mid" bit="0" width="5" value="0x03"/>` in
    //     query.scxml bakes the wire-MID into Query::default()'s header
    //   - Codegen now emits `RequestVariant::default() -> CodecZenohQuery(Query::default())`
    //     with Query.header = 0x03 → encode writes Query bytes →
    //     decode peeks 0x03 → CodecZenohQuery arm → byte-exact roundtrip.
    let req = Request {
        header: 0x1C,
        ..Request::default()
    };
    let bytes = req.encode_to_vec();
    assert_eq!(
        bytes.len(),
        4,
        "round-trip-safe Request: header + rid + wireexpr + query_default = 4 bytes"
    );

    let parsed = parse_frame_payload(&bytes).expect("Request envelope parses");
    assert_eq!(
        parsed.len(),
        1,
        "round-trip-safe Request yields exactly one record; got {parsed:?}"
    );
    assert!(
        matches!(parsed[0], NetworkMessage::Request(_)),
        "Request MID 0x1C dispatches to wz_codecs::request decoder"
    );
}

#[cfg(all(
    feature = "codec-request",
    feature = "codec-push",
    feature = "codec-response-final",
    feature = "codec-response",
    feature = "codec-declare"
))]
#[test]
fn parse_frame_payload_decodes_request_then_unknown_chain() {
    use wz_codecs::lent::Request;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R88 — chain test simplified alongside the Request roundtrip.
    // The default-state mismatch that previously polluted this test's
    // residual is gone after the SCE variant-default-uniformity fix.
    let req = Request {
        header: 0x1C,
        ..Request::default()
    };
    let mut bytes = req.encode_to_vec();
    let request_len = bytes.len();
    // Append an Unknown MID — synthetic 0x00 outside the {0x19..0x1F}
    // typed catalog. Pre-R115 this slot used 0x1E (DECLARE) as the
    // last un-typed network MID; the R110+R115 catalog completion
    // forced the refactor (see parse_frame_payload_unknown_mid_absorbs_remainder).
    bytes.extend_from_slice(&[0x00, 0x42, 0x43]);

    let parsed = parse_frame_payload(&bytes).expect("Request + Unknown batch parses");
    assert_eq!(
        parsed.len(),
        2,
        "two records: Request envelope then Unknown absorbing the tail; got {parsed:?}"
    );
    assert!(matches!(parsed[0], NetworkMessage::Request(_)));
    match &parsed[1] {
        NetworkMessage::Unknown { mid, body } => {
            assert_eq!(*mid, 0x00);
            assert_eq!(
                body.as_slice(),
                &bytes[request_len..],
                "Unknown.body absorbs from its header byte to end of payload"
            );
        }
        NetworkMessage::Request(_)
        | NetworkMessage::Push(_)
        | NetworkMessage::ResponseFinal(_)
        | NetworkMessage::Oam(_)
        | NetworkMessage::Interest(_)
        | NetworkMessage::Response(_)
        | NetworkMessage::Declare(_) => {
            panic!("expected Unknown second record")
        }
    }
}

#[cfg(feature = "codec-push")]
#[test]
fn parse_frame_payload_dispatches_push_mid_to_push_decoder() {
    use wz_codecs::lent::Push;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R90 — round-trip-safe Push using plain `Push::default()`.
    // After R88 variant-default-uniformity + R90 push.scxml's
    // `<sce:arm value="0x01" default="true"/>` on msg_put:
    //   - Push::default().body = CodecZenohMsgPut(MsgPut::default())
    //   - MsgPut::default().header = 0x01 (R88 baked MID)
    //   - encode writes msg_put bytes; decode peeks 0x01 → msg_put arm
    //   - byte-exact roundtrip.
    let push = Push {
        header: 0x1D,
        ..Push::default()
    };
    let bytes = wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec();

    let parsed = parse_frame_payload(&bytes).expect("Push envelope parses");
    assert_eq!(
        parsed.len(),
        1,
        "round-trip-safe Push yields exactly one record; got {parsed:?}"
    );
    assert!(
        matches!(parsed[0], NetworkMessage::Push(_)),
        "PUSH MID 0x1D dispatches to wz_codecs::push decoder"
    );
}

#[cfg(all(feature = "codec-push", feature = "codec-request"))]
#[test]
fn parse_frame_payload_decodes_push_then_request_chain() {
    use wz_codecs::lent::Push;
    use wz_codecs::lent::Request;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R90 — multi-codec batch: PUSH + REQUEST in one Frame.payload.
    // Both round-trip-safe constructions via R88's Default-uniformity.
    let push = Push {
        header: 0x1D,
        ..Push::default()
    };
    let req = Request {
        header: 0x1C,
        ..Request::default()
    };
    let mut bytes = wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec();
    bytes.extend_from_slice(&req.encode_to_vec());

    let parsed = parse_frame_payload(&bytes).expect("Push+Request batch parses");
    assert_eq!(parsed.len(), 2, "two records: Push then Request");
    assert!(matches!(parsed[0], NetworkMessage::Push(_)));
    assert!(matches!(parsed[1], NetworkMessage::Request(_)));
}

#[cfg(feature = "codec-response-final")]
#[test]
fn parse_frame_payload_dispatches_response_final_mid_to_response_final_decoder() {
    use wz_codecs::lent::ResponseFinal;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R91 — round-trip-safe ResponseFinal using plain
    // `ResponseFinal::default()`. After R88 variant-default-uniformity
    // the inner default state is byte-exact (no inner body to worry
    // about — ResponseFinal is header + request_id VLE only).
    let rf = ResponseFinal {
        header: 0x1A,
        ..ResponseFinal::default()
    };
    let bytes = rf.encode_to_vec();
    assert_eq!(
        bytes.len(),
        2,
        "round-trip-safe ResponseFinal: header(1) + request_id VLE(1) = 2 bytes"
    );

    let parsed = parse_frame_payload(&bytes).expect("ResponseFinal envelope parses");
    assert_eq!(
        parsed.len(),
        1,
        "round-trip-safe ResponseFinal yields exactly one record; got {parsed:?}"
    );
    assert!(
        matches!(parsed[0], NetworkMessage::ResponseFinal(_)),
        "RESPONSE_FINAL MID 0x1A dispatches to wz_codecs::response_final decoder"
    );
}

#[test]
fn parse_frame_payload_dispatches_oam_mid_to_oam_decoder() {
    use wz_codecs::lent::Oam;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R92 — round-trip-safe OAM with default header.enc=00 (UNIT)
    // selecting the empty ext_unit body via the declared default arm.
    let oam = Oam {
        header: 0x1F,
        ..Oam::default()
    };
    let bytes = oam.encode_to_vec();

    let parsed = parse_frame_payload(&bytes).expect("OAM envelope parses");
    assert_eq!(
        parsed.len(),
        1,
        "round-trip-safe OAM yields exactly one record; got {parsed:?}"
    );
    assert!(
        matches!(parsed[0], NetworkMessage::Oam(_)),
        "OAM MID 0x1F dispatches to wz_codecs::oam decoder"
    );
}

#[test]
fn parse_frame_payload_dispatches_interest_mid_to_interest_decoder() {
    use wz_codecs::lent::Interest;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R93 — round-trip-safe Interest envelope with default header
    // (mid=0x19, C/F/Z bits clear): wire form is header byte + VLE id (1
    // byte for id=0) = 2 bytes, structurally identical to a default
    // ResponseFinal aside from the MID. Default form leaves the inner
    // body absent because R94's `header.C || header.F` present-if on
    // the body embed evaluates false at C=F=0.
    let interest = Interest {
        header: 0x19,
        ..Interest::default()
    };
    let bytes = interest.encode_to_vec();
    assert_eq!(
        bytes.len(),
        2,
        "round-trip-safe Interest is_final form: header(1) + interest_id VLE(1) = 2 bytes"
    );

    let parsed = parse_frame_payload(&bytes).expect("Interest envelope parses");
    assert_eq!(
        parsed.len(),
        1,
        "round-trip-safe Interest yields exactly one record; got {parsed:?}"
    );
    assert!(
        matches!(parsed[0], NetworkMessage::Interest(_)),
        "INTEREST MID 0x19 dispatches to wz_codecs::interest decoder"
    );
}

#[cfg(feature = "codec-response")]
#[test]
fn parse_frame_payload_dispatches_response_mid_to_response_decoder() {
    use wz_codecs::lent::Response;
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R97 — round-trip-safe Response envelope with declared-default
    // arms across the chain: Response.header bakes MID 0x1B; its
    // peek-byte variant body defaults to Reply (0x04) per the R97
    // response.scxml `default="true"` arm; Reply's body in turn
    // defaults to MsgPut (0x01) per R90 push-shaped variant; and
    // each header along the chain bakes its own wire MID per R88
    // variant-default-uniformity. Net effect: encode(default) ->
    // decode(default) is byte-equivalent without explicit field
    // overrides beyond the outermost header.
    let resp = Response {
        header: 0x1B,
        ..Response::default()
    };
    // The Put inside the default Reply names no payload layout (R3008), and an
    // encoder refuses that, so it carries the empty inline payload explicitly.
    let bytes = wz_codecs_test_support::with_empty_inline_put_reply(resp).encode_to_vec();
    let parsed = parse_frame_payload(&bytes).expect("Response envelope parses");
    assert_eq!(
        parsed.len(),
        1,
        "round-trip-safe Response yields exactly one record; got {parsed:?}"
    );
    assert!(
        matches!(parsed[0], NetworkMessage::Response(_)),
        "RESPONSE MID 0x1B dispatches to wz_codecs::response decoder"
    );
}

#[test]
fn parse_frame_payload_dispatches_non_final_interest_with_body_byte() {
    use wz_codecs::interest::InterestHeaderCOrF;
    use wz_codecs::lent::{Interest, InterestBody};
    use wz_runtime_tokio::session_glue::{parse_frame_payload, NetworkMessage};

    // R94 — non-final Interest exercises the
    // `header.C || header.F` disjunction present-if landing the inner
    // body embed (`PresentIfPredicate::or_with` per SCE parser.rs L2398
    // grammar). header = 0x19 | 0x20 sets the CURRENT bit so the
    // codegen `if (header & 0x20) != 0 || (header & 0x40) != 0` branch
    // fires; body = InterestBody::default() emits a single 0x00 flags
    // byte (R=0 keeps keyexpr absent). No CodecError from
    // truncation = the body is present on the wire AND the cursor
    // advances past it before the (absent) ext-chain check.
    let interest = Interest {
        header: 0x19 | 0x20,
        header_c_or_f: Some(InterestHeaderCOrF::C {
            body: InterestBody::default(),
        }),
        ..Interest::default()
    };
    let bytes = interest.encode_to_vec();
    assert_eq!(
        bytes.len(),
        3,
        "non-final Interest: header(1) + interest_id VLE(1) + body_flags(1) = 3 bytes; got {bytes:?}"
    );
    assert_eq!(bytes[0], 0x39, "header carries MID 0x19 | C bit 0x20");
    assert_eq!(
        bytes[2], 0x00,
        "body header byte default = 0 (no R, no keyexpr)"
    );

    let parsed = parse_frame_payload(&bytes).expect("non-final Interest parses");
    assert_eq!(
        parsed.len(),
        1,
        "exactly one Interest record; got {parsed:?}"
    );
    match &parsed[0] {
        NetworkMessage::Interest(interest) => {
            assert!(interest.c(), "C flag survived round-trip");
            let body = wz_session_core::interest_build::interest_body(&interest.header_c_or_f);
            assert!(
                body.is_some(),
                "C set => body decoded; got {:?}",
                body.is_some()
            );
            let body = body.unwrap();
            assert_eq!(body.header, 0x00);
            assert!(body.keyexpr.is_none(), "R clear => keyexpr absent");
        }
        other => panic!("expected NetworkMessage::Interest, got {other:?}"),
    }
}

// R311fr — expects parse_frame_payload to reject a truncated Request
// body; that rejection only happens when the Request codec is present.
#[cfg(feature = "codec-request")]
#[test]
fn parse_frame_payload_truncated_request_returns_codec_error() {
    use wz_runtime_tokio::session_glue::parse_frame_payload;

    // Header only — Request::decode consumes 1 byte and then tries to
    // read the rid VLE, hitting NeedMoreBytes.
    let bytes = [0x1Cu8];
    parse_frame_payload(&bytes).expect_err("truncated Request body rejects");
}

// ─────────── R86 handle_inbound InitSyn peer_zid capture ───────────

#[test]
fn r86_handle_inbound_initsyn_captures_peer_zid() {
    use wz_runtime_tokio::session_glue::InboundFrame;

    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let actions = new_session_actions(driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    assert!(
        actions.fact_inbound_peer_zid(|slot| slot.is_none()),
        "slot starts empty"
    );

    // Hand-crafted InitSyn wire — FLAG_T_INIT_S (0x40) | T_MID_INIT
    // (0x01) header, 4-byte peer zid [0xB0..0xB3]. Mirrors
    // session_fsm_accepting_path::craft_initsyn_wire() shape so the
    // R78 integration test and this R86 unit test inspect the same
    // wire across the dispatch layers.
    let wire = vec![
        0x40 | 0x01, // FLAG_T_INIT_S | T_MID_INIT
        0x09,        // version
        0x31,        // cbyte: whatami=Peer wire(0x01), zid_len=4 (high nibble = 3)
        0xB0,
        0xB1,
        0xB2,
        0xB3, // zid (4 bytes)
        0x00, // sn_res
        0x00,
        0x00, // batch_size LE u16
    ];

    let frame = actions.handle_inbound(&wire).expect("InitSyn parses");
    actions.admit_init(&frame.control_facts());
    assert!(
        matches!(frame, InboundFrame::Init { is_ack: false, .. }),
        "wire decodes to InitSyn (is_ack=false)"
    );

    let captured = actions.fact_inbound_peer_zid(|slot| *slot);
    assert_eq!(
        captured.as_deref(),
        Some(&[0xB0, 0xB1, 0xB2, 0xB3][..]),
        "InitSyn arrival must capture peer_zid into inbound_peer_zid slot \
         (R86 wiring for RFC §5.M cookie binding)"
    );
}

#[test]
fn r86_handle_inbound_init_ack_does_not_overwrite_peer_zid() {
    use wz_runtime_tokio::session_glue::InboundFrame;

    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let actions = new_session_actions(driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");

    // Seed the slot to verify InitAck doesn't overwrite it (InitAck
    // is the Initiator side observing the listener; the listener's
    // zid is in body.zid but the SLOT is for inbound peer's zid in
    // the Accepting-side capture path, so semantic-wise InitAck
    // should NOT touch this slot to avoid cross-role confusion).
    let seeded = wz_runtime_tokio::session_glue::SessionZid::from([0xAA, 0xBB, 0xCC, 0xDD]);
    actions.fact_inbound_peer_zid(|slot| *slot = Some(seeded));

    // Hand-crafted InitAck wire — has different zid bytes
    // [0xC0..0xC3] AND a 4-byte cookie at the end, with both
    // FLAG_T_INIT_S (0x40) and FLAG_T_INIT_A (0x20) parent flags.
    let wire = vec![
        0x40 | 0x20 | 0x01, // FLAG_T_INIT_S | FLAG_T_INIT_A | T_MID_INIT
        0x09,
        0x31,
        0xC0,
        0xC1,
        0xC2,
        0xC3, // different zid (would be the responder's)
        0x00,
        0x00,
        0x00,
        0x04, // cookie_len VLE = 4
        0xDE,
        0xAD,
        0xBE,
        0xEF, // cookie
    ];

    let frame = actions.handle_inbound(&wire).expect("InitAck parses");
    actions.admit_init(&frame.control_facts());
    assert!(matches!(frame, InboundFrame::Init { is_ack: true, .. }));

    let after = actions.fact_inbound_peer_zid(|slot| *slot);
    assert_eq!(
        after,
        Some(seeded),
        "InitAck arrival must NOT overwrite inbound_peer_zid \
         (R86 capture is Accepting-side InitSyn only)"
    );
}

/// R311qh — the routing identity slot (`remote_peer_zid`, read via
/// `peer_zid()`) captures the remote peer's zid from BOTH handshake directions,
/// where the R86 `inbound_peer_zid` cookie slot captures only the Accepting-side
/// InitSyn. The two slots are deliberately distinct (see the R86 tests above).
#[test]
fn r311qh_peer_zid_captures_the_remote_zid_both_directions() {
    use wz_runtime_tokio::session_glue::InboundFrame;

    // ── Accepting side: InitSyn (zid 0xB0..0xB3) ──
    let acc_driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let acc = new_session_actions(acc_driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    assert!(acc.peer_zid().is_none(), "routing zid starts empty");
    let initsyn = vec![
        0x40 | 0x01, // FLAG_T_INIT_S | T_MID_INIT
        0x09,
        0x31, // version, cbyte (whatami Peer, zid_len 4)
        0xB0,
        0xB1,
        0xB2,
        0xB3, // zid
        0x00,
        0x00,
        0x00, // sn_res, batch_size
    ];
    let frame = acc.handle_inbound(&initsyn).expect("InitSyn parses");
    acc.admit_init(&frame.control_facts());
    assert!(matches!(frame, InboundFrame::Init { is_ack: false, .. }));
    assert_eq!(
        acc.peer_zid(),
        Some(vec![0xB0, 0xB1, 0xB2, 0xB3]),
        "Accepting side captures the InitSyn zid into the routing identity slot"
    );

    // ── Initiating side: InitAck (zid 0xC0..0xC3) — the side R86 keeps OUT of
    //    inbound_peer_zid, but which MUST still learn its peer's identity ──
    let ini_driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let ini = new_session_actions(ini_driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let initack = vec![
        0x40 | 0x20 | 0x01, // FLAG_T_INIT_S | FLAG_T_INIT_A | T_MID_INIT
        0x09,
        0x31, // version, cbyte
        0xC0,
        0xC1,
        0xC2,
        0xC3, // zid
        0x00,
        0x00,
        0x00,
        0x00,
        0x04, // sn_res, batch_size, cookie_len VLE = 4
        0xDE,
        0xAD,
        0xBE,
        0xEF, // cookie
    ];
    let frame = ini.handle_inbound(&initack).expect("InitAck parses");
    ini.admit_init(&frame.control_facts());
    assert!(matches!(frame, InboundFrame::Init { is_ack: true, .. }));
    assert_eq!(
        ini.peer_zid(),
        Some(vec![0xC0, 0xC1, 0xC2, 0xC3]),
        "Initiating side captures the InitAck zid into the routing identity slot"
    );
    assert!(
        ini.fact_inbound_peer_zid(|slot| slot.is_none()),
        "the R86 cookie slot stays untouched on the Initiating side"
    );
}

/// R311td — the WhatAmI role slot (`peer_whatami`, read via `peer_whatami_wire()`)
/// captures the remote peer's role (the raw 2-bit INIT wire form) from BOTH
/// handshake directions, alongside the routing zid (mirrors the r311qh test). The
/// gossip-policy prerequisite "F1": the driver maps this wire role to the graph's
/// API-form WHATAMI_* byte. Reuses the proven r311qh wire frames, changing only
/// the cbyte's whatami bits, so the frames parse identically.
#[test]
fn r311td_peer_whatami_captures_the_remote_role_both_directions() {
    use wz_runtime_tokio::session_glue::InboundFrame;

    // ── Accepting side: InitSyn, cbyte 0x30 = whatami Router (wire 0), zid_len 4 ──
    let acc_driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let acc = new_session_actions(acc_driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    assert!(acc.peer_whatami_wire().is_none(), "role starts empty");
    let initsyn = vec![
        0x40 | 0x01, // FLAG_T_INIT_S | T_MID_INIT
        0x09,
        0x30, // version, cbyte (whatami Router wire 0, zid_len 4)
        0xB0,
        0xB1,
        0xB2,
        0xB3, // zid
        0x00,
        0x00,
        0x00, // sn_res, batch_size
    ];
    let frame = acc.handle_inbound(&initsyn).expect("InitSyn parses");
    acc.admit_init(&frame.control_facts());
    assert!(matches!(frame, InboundFrame::Init { is_ack: false, .. }));
    assert_eq!(
        acc.peer_whatami_wire(),
        Some(0),
        "Accepting side captures the InitSyn whatami (wire Router)"
    );

    // ── Initiating side: InitAck, cbyte 0x32 = whatami Client (wire 2), zid_len 4 ──
    let ini_driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let ini = new_session_actions(ini_driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let initack = vec![
        0x40 | 0x20 | 0x01, // FLAG_T_INIT_S | FLAG_T_INIT_A | T_MID_INIT
        0x09,
        0x32, // version, cbyte (whatami Client wire 2, zid_len 4)
        0xC0,
        0xC1,
        0xC2,
        0xC3, // zid
        0x00,
        0x00,
        0x00,
        0x00,
        0x04, // sn_res, batch_size, cookie_len VLE = 4
        0xDE,
        0xAD,
        0xBE,
        0xEF, // cookie
    ];
    let frame = ini.handle_inbound(&initack).expect("InitAck parses");
    ini.admit_init(&frame.control_facts());
    assert!(matches!(frame, InboundFrame::Init { is_ack: true, .. }));
    assert_eq!(
        ini.peer_whatami_wire(),
        Some(2),
        "Initiating side captures the InitAck whatami (wire Client)"
    );
}

/// R311kv — the peer's OPEN-advertised lease lands in `peer_open_lease_ms`
/// (pico adopts it at the same arrival points, unicast/transport.c:193/269).
/// The wire rides the R311ku compact seconds form (7000ms -> T=1 + VLE 7),
/// so this also pins the full chain: encode compacts -> parse projects back
/// -> capture is ms.
///
/// R2782 — driven through the initiator's handshake. The capture is the
/// ADMITTED OpenAck's, and an OpenAck is admitted only while one is awaited:
/// a parse alone takes nothing, which is what stops a replayed OpenAck after
/// `Established` from rewriting the lease.
#[cfg(all(feature = "session-unicast-open", feature = "codec-open-body"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inbound_openack_captures_peer_advertised_lease_ms() {
    use wz_runtime_tokio::session_glue::poll_and_dispatch_one;
    use wz_runtime_tokio::{LinkEvent, RxFrame};
    use wz_runtime_tokio_test_support::QueueDriver;

    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopDriver::default());
    let actions = new_session_actions(driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    engine.process_event(SessionFsmUnicastEvent::OutboundStart);
    engine.process_event(SessionFsmUnicastEvent::LinkOpened);
    assert_eq!(actions.fact_peer_open_lease_ms(|slot| *slot), None);

    let mut peer_params = fixture_session_init_params();
    peer_params.lease_ms = 7_000;
    let open_ack = wz_session_core::handshake_encode::encode_open(&peer_params, true, None, &[])
        .expect("synthetic OpenAck encodes");

    for wire in [craft_initack_wire(&[0x11; 8]), open_ack] {
        let mut queue = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);
        let _ = poll_and_dispatch_one(&mut queue, &actions, &mut engine).await;
    }
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
    assert_eq!(
        actions.fact_peer_open_lease_ms(|slot| *slot),
        Some(7_000),
        "peer's advertised lease captured in milliseconds"
    );
}
