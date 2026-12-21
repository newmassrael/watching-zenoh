// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y205 (transport-multilink IMPL-1) — the AP-side ephemeral-RSA glue for
//! the §5.1 multi-link aggregation feature: the process-wide ephemeral keypair
//! plus the open / accept [`MultiLinkDispatch`] constructors.
//!
//! # Why the crypto lives here
//!
//! The 0x4 multilink handshake is the SAME mutual RSA challenge-response as the
//! pubkey auth method, and `rsa` requires std — so the concrete
//! [`PubKeyMethod`] (`wz_auth::pubkey`) is built only where std is,
//! not in the no_std session kernel. The kernel holds only the rsa-free
//! [`MultiLinkDispatch`] (the 0x4 envelope + the single-method driver); this
//! module INJECTS the concrete method into it, the wz analogue of zenoh's
//! `MultiLink::make` building an `AuthPubKey` and handing it to `MultiLinkFsm`.
//!
//! # Ephemeral, process-wide
//!
//! zenoh mints a fresh `KEY_SIZE = 512` RSA key inside each `MultiLink::make`
//! (`unicast/establishment/ext/multilink.rs`); wz mints ONE per process (the
//! node's aggregation identity, not a per-session secret) via a [`OnceLock`], so
//! every link this node opens / accepts presents a stable ephemeral pubkey — the
//! key by which a second link is bound to the same logical session (the
//! config-equality gate is IMPL-2). The responder disables key lookup
//! (`None` = accept any initiator key), mirroring zenoh's
//! `MultiLink::make` `auth.disable_lookup()`.
//!
//! # Scope
//!
//! IMPL-1 provides the keypair + the two dispatch constructors ONLY; they are
//! NOT yet wired into the live Init / Open establishment path (that transplant,
//! plus the `MultiLinkSink` aggregation core and the add-link decision, is
//! IMPL-2). The 0x4 wire round-trip is unit-tested here (where `rsa` is
//! available).

use std::sync::Arc;
use std::sync::OnceLock;

use wz_auth::pubkey::rsa::RsaPrivateKey;

use wz_auth::pubkey::{generate_keypair, PubKeyMethod};
use wz_session_core::extmultilink::MultiLinkDispatch;

use crate::session_glue::SessionLinkActions;

/// The process-wide ephemeral RSA-512 multilink identity, minted once.
static MULTILINK_KEYPAIR: OnceLock<RsaPrivateKey> = OnceLock::new();

/// The RSA key size zenoh's multilink uses (`KEY_SIZE` in
/// `unicast/establishment/ext/multilink.rs`). Ephemeral + AP-only; the wire is
/// key-size-agnostic, so this stays byte-compatible with a zenohd peer that
/// mints its own 512-bit multilink key.
const MULTILINK_KEY_SIZE: usize = 512;

/// The process-wide ephemeral RSA-512 multilink keypair, minting it from OS
/// entropy on first access. Stable for the process lifetime: it is the node's
/// multi-link aggregation identity (the pubkey a peer's second link is matched
/// against), not a per-session secret.
///
/// # Panics
///
/// If RSA key generation fails (OS entropy unavailable) — an unrecoverable
/// environment fault at node bring-up, the wz analogue of zenoh's `?` in
/// `MultiLink::make`. It is drawn once, before any link is dialed.
pub fn multilink_keypair() -> &'static RsaPrivateKey {
    MULTILINK_KEYPAIR.get_or_init(|| {
        generate_keypair(MULTILINK_KEY_SIZE)
            .expect("ephemeral multilink RSA-512 keypair generation")
    })
}

/// Build the OPEN-side (initiator) [`MultiLinkDispatch`] over this node's
/// ephemeral keypair — it offers the node's pubkey on InitSyn and proves
/// possession by decrypting + relaying the responder's challenge. The wz mirror
/// of zenoh's `MultiLink::open` driving `pubkey::StateOpen`.
pub fn open_multilink_dispatch() -> MultiLinkDispatch {
    MultiLinkDispatch::new(Box::new(PubKeyMethod::initiator(
        multilink_keypair().clone(),
    )))
}

/// Build the ACCEPT-side (responder) [`MultiLinkDispatch`] over this node's
/// ephemeral keypair, with key lookup DISABLED (`None` = accept any initiator
/// key — zenoh's `MultiLink::make` `auth.disable_lookup()`). It challenges the
/// initiator and captures its ephemeral pubkey (the key IMPL-2 binds a second
/// link to the logical session by).
pub fn accept_multilink_dispatch() -> MultiLinkDispatch {
    MultiLinkDispatch::new(Box::new(PubKeyMethod::responder(
        multilink_keypair().clone(),
        None,
    )))
}

/// R311y205 (transport-multilink IMPL-2b-iii) — the outcome of aggregating a
/// SECOND (or later) established link into a `primary` link's logical session
/// (the multilink JOIN decision).
pub enum JoinOutcome {
    /// The link aggregated: drive its steady state with this "joined" actions
    /// handle — the transplant, re-homing the secondary link's `LinkState` onto
    /// the primary's SHARED `SessionCore` (so its RX admits against the shared
    /// per-channel rx-SN gate and its sends route across the shared link set),
    /// while keeping the secondary's own per-link lease / F2 state. No new
    /// forwarder face is registered; the link shares the primary's face.
    Joined(Arc<SessionLinkActions>),
    /// Rejected — the second link's captured ephemeral pubkey did NOT byte-match
    /// the session's bound identity (config-equality failure). An INVALID
    /// (0x02) link-only close was emitted on the secondary's own link.
    InvalidPubkey,
    /// Rejected — the session already holds `max_links` links. A MAX_LINKS
    /// (0x04) link-only close was emitted on the secondary's own link.
    OverLimit,
    /// Rejected — the runtime had no room for the joined binding
    /// ([`wz_session_core::link::HeapRefused`]). A GENERIC link-only close was emitted on the
    /// secondary's own link, and the session's link set is as it was.
    HeapRefused,
}

/// Emit the aggregation-reject link-only close on `secondary`'s own link, when
/// the close codec is present. A no-op stub otherwise (signature-stable).
fn reject_link(secondary: &Arc<SessionLinkActions>, reason: u8) {
    #[cfg(feature = "codec-close")]
    secondary.send_link_close(reason);
    #[cfg(not(feature = "codec-close"))]
    let _ = (secondary, reason);
}

/// R311y205 (transport-multilink IMPL-2b-iii) — the multilink JOIN: aggregate the
/// established `secondary` link into `primary`'s logical session. This is the wz
/// analogue of zenoh's `init_existing_transport_unicast` add-link path, and the
/// reusable core both a wz↔wz e2e and the accept-loop `Step::Opened` add-link
/// decision drive.
///
/// Steps (MF-D order — GATE before any mutation): (1) config-equality on the
/// captured ephemeral pubkey FIRST, minting the [`PubkeyBound`] witness (INVALID
/// reject on mismatch/absence) so a mismatched link is unrepresentable as an
/// `add_link` argument AND a rejected link leaves the primary's single-link send
/// path completely untouched (no `register_first_link` side effect); (2) register
/// the primary's OWN link into the shared set (idempotent — link 1 was driving
/// single-link until now); (3) enforce `max_links` room (MAX_LINKS reject when
/// full); (4) on success attach the secondary's `LinkState` to the shared core
/// and return the transplant handle. The caller drives the returned handle in
/// place of the secondary's own actions (whose throwaway `SessionCore` is then
/// discarded).
///
/// [`PubkeyBound`]: wz_session_core::session_actions::PubkeyBound
pub fn join_link(
    primary: &Arc<SessionLinkActions>,
    secondary: &Arc<SessionLinkActions>,
    max_links: usize,
) -> JoinOutcome {
    use wz_session_core::extmultilink::{CLOSE_REASON_INVALID, CLOSE_REASON_MAX_LINKS};

    // (1) config-equality gate FIRST (MF-D) — mint the PubkeyBound witness on the
    // captured ephemeral multilink pubkey BEFORE mutating the primary's link set,
    // so a REJECTED link (mismatched or uncaptured pubkey) leaves the primary's
    // single-link send path untouched (`register_first_link` is not reached).
    let candidate = match secondary.multilink_pubkey() {
        Some(k) => k,
        None => {
            reject_link(secondary, CLOSE_REASON_INVALID);
            return JoinOutcome::InvalidPubkey;
        }
    };
    let bound = match primary.authorize_link(&candidate) {
        Some(b) => b,
        None => {
            reject_link(secondary, CLOSE_REASON_INVALID);
            return JoinOutcome::InvalidPubkey;
        }
    };

    // (2) the primary's own link joins the aggregation set (idempotent) — only
    // now that the gate has passed.
    primary.register_first_link(primary.link.clone());

    // (3) max_links room — the primary's registered link counts toward the limit.
    if primary.link_count() >= max_links {
        reject_link(secondary, CLOSE_REASON_MAX_LINKS);
        return JoinOutcome::OverLimit;
    }

    // (4) the transplant handle bound to the shared core, made before the secondary's
    // LinkState joins the core's link set, so a binding the runtime has no room for leaves
    // the set as it was. R2952 — through the runtime's `wrap_actions`, so the joined binding
    // gets the same block-first hand-off the first one did.
    let Ok(joined) = SessionLinkActions::<crate::runtime_impl::TokioRuntime>::joined(
        primary.core.clone(),
        secondary.link.clone(),
    ) else {
        reject_link(
            secondary,
            wz_session_core::close_reason::CloseReason::Generic as u8,
        );
        return JoinOutcome::HeapRefused;
    };
    primary.add_link(secondary.link.clone(), bound);
    JoinOutcome::Joined(joined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_auth::pubkey::rsa::traits::PublicKeyParts;
    use wz_auth::pubkey::rsa::RsaPublicKey;
    use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
    use wz_session_core::vle::write_zbuf;

    /// Reconstruct zenoh's `ZPublicKey` encoding (two ZBufs, `n` then `e`, each
    /// little-endian) from a public key — the SAME bytes `wz_auth::pubkey`'s
    /// private `encode_pubkey` emits. The anti-mux assertion compares the 0x4
    /// InitSyn body against this, so it must match `encode_pubkey` exactly.
    fn expected_pubkey_zbufs(key: &RsaPublicKey) -> Vec<u8> {
        let mut out = Vec::new();
        write_zbuf(&mut out, &key.n().to_bytes_le());
        write_zbuf(&mut out, &key.e().to_bytes_le());
        out
    }

    /// Wrap a single emitted ext into the `&[ExtEntryOwned]` a recv stage reads.
    fn as_exts(ext: Option<ExtEntryOwned>) -> Vec<ExtEntryOwned> {
        ext.into_iter().collect()
    }

    /// The PRIMARY IMPL-1 gate: drive an initiator and a responder
    /// `MultiLinkDispatch` through the full four-message 0x4 handshake and assert
    /// (a) it completes, (b) mutual pubkey capture, (c) the 0x4 header bytes, and
    /// (d) the anti-mux un-wrapped body.
    #[test]
    fn multilink_0x4_handshake_round_trip() {
        // Distinct initiator / responder keypairs (a real 2-node deployment). The
        // responder's lookup PINS the initiator's exact pubkey (`Some([init_pub])`)
        // so a completed handshake PROVES the responder captured the correct
        // initiator key (b, responder side); the challenge verifying on OpenSyn
        // proves the initiator re-encrypted under the correct responder key it
        // captured on InitAck (b, initiator side).
        let init_priv = generate_keypair(512).unwrap();
        let init_pub = RsaPublicKey::from(&init_priv);
        let resp_priv = generate_keypair(512).unwrap();

        let mut open = MultiLinkDispatch::new(Box::new(PubKeyMethod::initiator(init_priv)));
        let mut accept = MultiLinkDispatch::new(Box::new(PubKeyMethod::responder(
            resp_priv,
            Some(vec![init_pub.clone()]),
        )));
        accept.set_challenge_nonce(0x1122_3344_5566_7788);

        // InitSyn (initiator -> responder): 0x4 ZBuf { my_pubkey }.
        let init_syn = open.open_init_syn().unwrap().expect("InitSyn 0x4 ext");
        assert_eq!(init_syn.header, 0x44, "InitSyn: EXT_ENC_ZBUF | 0x04");
        // (d) anti-mux: the 0x4 body is the bare ZPublicKey bytes (no inner 0x41
        // method-id header) — byte-identical to what encode_pubkey produces.
        match &init_syn.body {
            ExtEntryOwnedVariant::CodecZenohExtZbuf(z) => assert_eq!(
                z.value.as_slice(),
                expected_pubkey_zbufs(&init_pub).as_slice(),
                "InitSyn 0x4 body is the un-wrapped ZPublicKey (n-ZBuf first), NOT a muxed inner chain"
            ),
            other => panic!("InitSyn 0x4 body must be a ZBuf, got {other:?}"),
        }
        accept
            .accept_recv_init_syn(&as_exts(Some(init_syn)))
            .unwrap();

        // InitAck (responder -> initiator): 0x4 ZBuf { my_pubkey, challenge_ct }.
        let init_ack = accept.accept_init_ack().unwrap().expect("InitAck 0x4 ext");
        assert_eq!(init_ack.header, 0x44, "InitAck: EXT_ENC_ZBUF | 0x04");
        open.open_recv_init_ack(&as_exts(Some(init_ack))).unwrap();

        // OpenSyn (initiator -> responder): 0x4 ZBuf { challenge_reenc }.
        let open_syn = open.open_open_syn().unwrap().expect("OpenSyn 0x4 ext");
        assert_eq!(open_syn.header, 0x44, "OpenSyn: EXT_ENC_ZBUF | 0x04");
        // (a)/(b): the responder decrypts the re-encrypted challenge and checks it
        // equals the nonce it issued — succeeds ONLY if both captures were correct.
        accept
            .accept_recv_open_syn(&as_exts(Some(open_syn)))
            .expect("responder verifies the challenge round-trip");

        // OpenAck (responder -> initiator): 0x4 Unit (bare confirmation).
        let open_ack = accept.accept_open_ack().unwrap().expect("OpenAck 0x4 ext");
        assert_eq!(
            open_ack.header, 0x04,
            "OpenAck: bare Unit 0x04, no encoding marker"
        );
        assert!(
            matches!(open_ack.body, ExtEntryOwnedVariant::CodecZenohExtUnit(_)),
            "OpenAck 0x4 body is a Unit"
        );
        // (a): the initiator requires the OpenAck Unit confirmation to complete.
        open.open_recv_open_ack(&as_exts(Some(open_ack)))
            .expect("initiator accepts the OpenAck confirmation");
    }

    /// The ephemeral-keypair glue constructors drive a complete handshake: a
    /// self-dial (open + accept both over the process-wide key, responder lookup
    /// disabled) exercises `multilink_keypair` / `open_multilink_dispatch` /
    /// `accept_multilink_dispatch` end-to-end.
    #[test]
    fn glue_constructors_complete_a_handshake() {
        // The process-wide key is stable across calls (OnceLock).
        assert_eq!(
            multilink_keypair(),
            multilink_keypair(),
            "the ephemeral keypair is minted once, process-wide"
        );

        let mut open = open_multilink_dispatch();
        let mut accept = accept_multilink_dispatch();
        accept.set_challenge_nonce(0xDEAD_BEEF_0000_0001);

        let init_syn = open.open_init_syn().unwrap();
        accept.accept_recv_init_syn(&as_exts(init_syn)).unwrap();
        let init_ack = accept.accept_init_ack().unwrap();
        open.open_recv_init_ack(&as_exts(init_ack)).unwrap();
        let open_syn = open.open_open_syn().unwrap();
        accept.accept_recv_open_syn(&as_exts(open_syn)).unwrap();
        let open_ack = accept.accept_open_ack().unwrap();
        open.open_recv_open_ack(&as_exts(open_ack)).unwrap();
    }

    /// R311y205 (slice-1 MF-A) — a wz ACCEPTOR with a multilink dispatch
    /// installed, fed an InitSyn that carries NO 0x4 ext (a stock zenohd peer or
    /// a `max_links=1` wz node), gracefully falls back to SINGLE-link: the accept
    /// side's first recv returns Ok (NOT a "missing pubkey" reject → no teardown),
    /// the acceptor's InitAck stages NO 0x4 ext, and no ephemeral pubkey is
    /// captured. The wz mirror of zenoh's `state.pubkey = None; return Ok`.
    #[test]
    fn acceptor_absent_0x4_disables_multilink_single_link() {
        let mut accept = accept_multilink_dispatch();
        accept.set_challenge_nonce(0x0102_0304_0506_0708);

        // The peer's InitSyn carries no 0x4 ext.
        accept
            .accept_recv_init_syn(&[])
            .expect("absent 0x4 -> graceful single-link fallback, NOT a teardown reject");

        // The acceptor emits NO 0x4 ext on its InitAck (multilink disabled).
        assert!(
            accept.accept_init_ack().unwrap().is_none(),
            "a disabled multilink dispatch stages no 0x4 Z_EXT_MULTILINK on its InitAck"
        );
        // Nothing was captured to bind a second link against.
        assert!(
            accept.captured_peer_pubkey().is_none(),
            "single-link fallback captures no ephemeral pubkey"
        );
    }

    /// The open-side symmetry of MF-A: the initiator always OFFERS its 0x4 on
    /// InitSyn, but if the peer's InitAck carries none (a non-multilink peer), it
    /// gracefully disables multilink — its subsequent OpenSyn stages no 0x4.
    #[test]
    fn initiator_absent_initack_0x4_disables_multilink() {
        let mut open = open_multilink_dispatch();
        assert!(
            open.open_init_syn().unwrap().is_some(),
            "the initiator always offers its ephemeral pubkey on InitSyn"
        );
        open.open_recv_init_ack(&[])
            .expect("absent InitAck 0x4 -> graceful disable, NOT a reject");
        assert!(
            open.open_open_syn().unwrap().is_none(),
            "a disabled dispatch stages no 0x4 OpenSyn (single-link fallback)"
        );
    }

    /// R311y205 (slice-1 MF-D test-gap) — `join_link`'s REJECT path: a 2nd link
    /// whose captured ephemeral pubkey does NOT match the logical session's bound
    /// identity is rejected `InvalidPubkey`, a LINK-ONLY INVALID(0x02) close is
    /// emitted on the secondary's own link, and — because the config-equality
    /// gate now runs BEFORE any link-set mutation — the primary's own link is NOT
    /// registered into the aggregation set (its single-link send path is
    /// untouched). Complements the e2e assertion 4, which drives `authorize_link`
    /// directly rather than `join_link`.
    #[cfg(feature = "codec-close")]
    #[test]
    fn join_link_rejects_tampered_pubkey_and_leaves_primary_untouched() {
        let (primary, _primary_driver) = crate::test_fixtures::recording_actions();
        let (secondary, secondary_driver) = crate::test_fixtures::recording_actions();

        // Bind the primary's logical-session identity to one ephemeral key and
        // give the secondary a TAMPERED captured key (differs in the last byte):
        // a genuine config-equality mismatch driven THROUGH join_link.
        let bound_key = vec![0x01u8, 0x02, 0x03, 0x04];
        let mut tampered = bound_key.clone();
        *tampered.last_mut().unwrap() ^= 0xFF;
        primary.core.fact_multilink_pubkey(|s| *s = Some(bound_key));
        secondary
            .core
            .fact_multilink_pubkey(|s| *s = Some(tampered));

        let outcome = join_link(&primary, &secondary, 2);
        assert!(
            matches!(outcome, JoinOutcome::InvalidPubkey),
            "a 2nd link whose captured pubkey mismatches the session identity is rejected INVALID"
        );

        // MF-D: the rejected join did NOT register the primary's own link, so the
        // existing single-link session's send path is unaffected.
        assert_eq!(
            primary.link_count(),
            0,
            "a rejected 2nd link does NOT register the primary's link (send path untouched)"
        );

        // A single LINK-ONLY INVALID(0x02) close was emitted on the secondary.
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "exactly one reject close on the secondary's own link"
        );
        let expected = wz_session_core::handshake_encode::encode_close(
            wz_session_core::extmultilink::CLOSE_REASON_INVALID,
            /*session=*/ false,
        );
        assert_eq!(
            secondary_driver.frame_bytes(0),
            expected,
            "the reject is a LINK-ONLY (S=0) close carrying zenoh reason INVALID (0x02)"
        );
    }

    /// R311y217 — join two recording-driver links onto ONE shared core, both ALIVE
    /// and of the SAME reliability class (Reliable), with QoS negotiated on (so a
    /// non-DEFAULT priority is NOT clamped). The caller then assigns each link's
    /// priority band and sends prioritized Puts, observing WHICH physical link
    /// (which driver) each rode. `primary.link` is index 0, `secondary.link` index
    /// 1 in the aggregation set (join order), which fixes the first-seen tie-break.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close"
    ))]
    fn joined_qos_pair() -> (
        Arc<SessionLinkActions>,
        Arc<SessionLinkActions>,
        Arc<crate::test_fixtures::RecordingLinkDriver>,
        Arc<crate::test_fixtures::RecordingLinkDriver>,
    ) {
        // R2943 — two TCP links: both in the reliable class by their protocol,
        // with nothing declared, which is where every leg below starts.
        use wz_session_core::link::LinkKind;
        joined_qos_pair_over(LinkKind::Tcp, LinkKind::Tcp)
    }

    /// [`joined_qos_pair`] over links of the given kinds, so a leg can put two
    /// protocols of different intrinsic reliability in one aggregate.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close"
    ))]
    fn joined_qos_pair_over(
        primary_kind: wz_session_core::link::LinkKind,
        secondary_kind: wz_session_core::link::LinkKind,
    ) -> (
        Arc<SessionLinkActions>,
        Arc<SessionLinkActions>,
        Arc<crate::test_fixtures::RecordingLinkDriver>,
        Arc<crate::test_fixtures::RecordingLinkDriver>,
    ) {
        let (primary, primary_driver) = crate::test_fixtures::recording_actions_over(primary_kind);
        let (secondary, secondary_driver) =
            crate::test_fixtures::recording_actions_over(secondary_kind);

        // Matching ephemeral identity so the config-equality gate authorizes.
        let key = vec![0x0Au8, 0x0B, 0x0C, 0x0D];
        primary
            .core
            .fact_multilink_pubkey(|s| *s = Some(key.clone()));
        secondary.core.fact_multilink_pubkey(|s| *s = Some(key));
        assert!(
            matches!(join_link(&primary, &secondary, 2), JoinOutcome::Joined(_)),
            "the 2nd link joins the shared core"
        );

        primary.enter_established();
        secondary.enter_established();

        assert!(
            primary.set_qos_offer(true),
            "qos offer applies (no lowlatency)"
        );
        primary.negotiate_qos_against_peer(true);
        assert!(primary.is_qos(), "qos negotiated on");

        (primary, secondary, primary_driver, secondary_driver)
    }

    /// R311y217 — multilink priority-select over the IMMEDIATE send path: with QoS
    /// negotiated, `select_link` routes each frame to the link whose priority BAND
    /// covers it (the wz mirror of zenoh's per-channel `select`). A high-priority
    /// Put rides the high-band link, a low-priority Put the low-band link; a
    /// repeat pins to the SAME link (one-conduit=one-link determinism, no flap).
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close"
    ))]
    #[test]
    fn multilink_priority_select_routes_by_band() {
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;

        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();
        // primary = high band [Control..=InteractiveLow], secondary = low band
        // [DataHigh..=Background] — DISTINCT, non-overlapping.
        primary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::InteractiveLow,
        )));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::DataHigh,
            Priority::Background,
        )));

        // A high-priority Put rides the HIGH-band link (primary), not the low one.
        primary
            .send_push_literal_qos("seg/high", b"h", true, Priority::RealTime)
            .expect("high-priority send");
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "high Put on the high-band link"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            0,
            "NOT on the low-band link"
        );

        // A low-priority Put rides the LOW-band link (secondary).
        primary
            .send_push_literal_qos("seg/low", b"l", true, Priority::Background)
            .expect("low-priority send");
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "low Put on the low-band link"
        );
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "the high-band link is untouched by the low Put"
        );

        // Determinism / one-conduit=one-link: a repeat high Put pins to the SAME
        // link (no frame-to-frame flap that would reorder the peer's RX conduit).
        primary
            .send_push_literal_qos("seg/high", b"h2", true, Priority::RealTime)
            .expect("repeat high-priority send");
        assert_eq!(
            primary_driver.frame_count(),
            2,
            "the repeat high Put re-pins to the high-band link"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "the low-band link is unchanged"
        );
    }

    /// R311y217 (#3 — the sharp SN-safety case) — a BATCH drain routes each
    /// flushed frame by ITS OWN conduit (the stage's priority + the frame's own
    /// R flag, R311y222's (priority, reliability) key), NOT by whatever message
    /// happened to trigger the drain. Stage a HIGH frame and a LOW frame in one
    /// batch window: the HIGH frame MUST ride the HIGH-band link and the LOW
    /// frame the low-band one — routing either by the other's priority would
    /// split one conduit across links and trip the peer's
    /// per-(priority,reliability) RX SN gate.
    ///
    /// R311y835 moved the TRIGGER, not the claim: this body used to assert that
    /// the LOW message's arrival flushed the open HIGH frame, which was wz's
    /// flush-on-priority-change stand-in for per-priority staging. zenoh does
    /// not do that — an arriving Background message never drains a RealTime
    /// batch (`pipeline.rs` stages each priority independently) — so the
    /// interleave now defers and the DRAIN is what routes.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    #[test]
    fn multilink_batch_drain_routes_each_frame_by_its_own_conduit() {
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;

        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();
        primary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::InteractiveLow,
        )));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::DataHigh,
            Priority::Background,
        )));

        primary.batch_start().expect("batch_start");

        // Open a HIGH-band frame in the batch window (deferred, not yet flushed).
        primary
            .send_push_literal_qos("b/high", b"H", true, Priority::RealTime)
            .expect("batched high send");
        assert_eq!(
            primary_driver.frame_count(),
            0,
            "the high frame sits in the open batch window"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            0,
            "nothing on the low-band link yet"
        );

        // A LOW message opens its OWN conduit's frame (R311y835) — it neither
        // rides the HIGH frame nor drains it.
        primary
            .send_push_literal_qos("b/low", b"L", true, Priority::Background)
            .expect("batched low send opens the low conduit");
        assert_eq!(
            primary_driver.frame_count(),
            0,
            "an arriving LOW message must not drain the staged HIGH frame"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            0,
            "nor emit its own frame before the window drains"
        );

        // The drain emits BOTH, each on the link its own band selects.
        primary.batch_flush().expect("batch_flush");
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "the HIGH frame rode the HIGH-band link (its own conduit, not the LOW frame's)"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "the LOW frame rode the low-band link"
        );
    }

    /// ARCHITECTURE section 9.1 -- a link of an aggregate that LENDS its outbound
    /// slots, in front of a recorder: what reaches the recorder is what the link
    /// would write, and the counters say through which door it came.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    struct LendingRecorder {
        inner: Arc<crate::test_fixtures::RecordingLinkDriver>,
        /// Slot memory by slot number; `Some` while lent.
        slots: std::sync::Mutex<Vec<Option<Box<[u8]>>>>,
        by_slot: std::sync::atomic::AtomicUsize,
        aborts: std::sync::atomic::AtomicUsize,
        /// Whether the link begins no frame handed over as bytes to be kept.
        busy: std::sync::atomic::AtomicBool,
    }

    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    impl LendingRecorder {
        fn over(kind: wz_session_core::link::LinkKind) -> Arc<Self> {
            Arc::new(Self {
                inner: crate::test_fixtures::recording_driver_over(kind),
                slots: std::sync::Mutex::new(Vec::new()),
                by_slot: Default::default(),
                aborts: Default::default(),
                busy: Default::default(),
            })
        }
        fn outstanding(&self) -> usize {
            self.slots
                .lock()
                .expect("slots")
                .iter()
                .filter(|s| s.is_some())
                .count()
        }
        fn count(counter: &std::sync::atomic::AtomicUsize) -> usize {
            counter.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    impl wz_session_core::link::BoxedLinkDriver for LendingRecorder {
        fn send_blocking(
            &self,
            bytes: &[u8],
            r: wz_session_core::reliability::Reliability,
        ) -> wz_session_core::link::LinkSendOutcome {
            self.inner.send_blocking(bytes, r)
        }
        fn send_prioritized(
            &self,
            bytes: &[u8],
            r: wz_session_core::reliability::Reliability,
            p: wz_session_core::qos::Priority,
        ) -> wz_session_core::link::LinkSendOutcome {
            self.inner.send_prioritized(bytes, r, p)
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
        fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
            self.inner.link_subject()
        }
        fn tx_slot_acquire(
            &self,
            want: usize,
            _p: wz_session_core::qos::Priority,
        ) -> Option<wz_session_core::link::TxSlotGrant> {
            let mut slots = self.slots.lock().expect("slots");
            slots.push(Some(vec![0u8; want].into_boxed_slice()));
            Some(wz_session_core::link::TxSlotGrant {
                slot: wz_session_core::link::TxSlot((slots.len() - 1) as u32),
                headroom: 0,
            })
        }
        fn tx_slot_storage(&self, slot: wz_session_core::link::TxSlot) -> (*mut u8, usize) {
            let mut slots = self.slots.lock().expect("slots");
            let mem = slots[slot.0 as usize].as_mut().expect("a lent slot");
            // The boxed slice does not move while it is lent.
            (mem.as_mut_ptr(), mem.len())
        }
        fn tx_slot_send(
            &self,
            slot: wz_session_core::link::TxSlot,
            start: usize,
            len: usize,
            r: wz_session_core::reliability::Reliability,
            p: wz_session_core::qos::Priority,
        ) -> wz_session_core::link::LinkSendOutcome {
            let mem = self.slots.lock().expect("slots")[slot.0 as usize]
                .take()
                .expect("a lent slot");
            self.by_slot
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.send_prioritized(&mem[start..start + len], r, p)
        }
        fn tx_slot_abort(&self, slot: wz_session_core::link::TxSlot) {
            self.slots.lock().expect("slots")[slot.0 as usize]
                .take()
                .expect("a lent slot");
            self.aborts
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        fn tx_offer_copied(
            &self,
            bytes: &[u8],
            r: wz_session_core::reliability::Reliability,
            p: wz_session_core::qos::Priority,
        ) -> Option<wz_session_core::link::LinkSendOutcome> {
            if self.busy.load(std::sync::atomic::Ordering::SeqCst) {
                return None;
            }
            Some(self.inner.send_prioritized(bytes, r, p))
        }
    }

    /// [`joined_qos_pair`] over two lending TCP links, with the primary on the
    /// HIGH band and the secondary on the LOW band.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    fn joined_lending_pair() -> (
        Arc<SessionLinkActions>,
        Arc<SessionLinkActions>,
        Arc<LendingRecorder>,
        Arc<LendingRecorder>,
    ) {
        use crate::runtime_impl::TokioTime;
        use wz_session_core::link::LinkKind;
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;

        let primary_link = LendingRecorder::over(LinkKind::Tcp);
        let secondary_link = LendingRecorder::over(LinkKind::Tcp);
        let params = wz_runtime_tokio_test_support::fixture_session_init_params;
        let primary = crate::session_glue::new_session_actions(
            primary_link.clone(),
            params(),
            TokioTime::new(),
        )
        .expect("the heap has room");
        let secondary = crate::session_glue::new_session_actions(
            secondary_link.clone(),
            params(),
            TokioTime::new(),
        )
        .expect("the heap has room");
        let key = vec![0x0Au8, 0x0B, 0x0C, 0x0D];
        primary
            .core
            .fact_multilink_pubkey(|s| *s = Some(key.clone()));
        secondary.core.fact_multilink_pubkey(|s| *s = Some(key));
        assert!(matches!(
            join_link(&primary, &secondary, 2),
            JoinOutcome::Joined(_)
        ));
        primary.enter_established();
        secondary.enter_established();
        assert!(primary.set_qos_offer(true));
        primary.negotiate_qos_against_peer(true);
        primary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::InteractiveLow,
        )));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::DataHigh,
            Priority::Background,
        )));
        (primary, secondary, primary_link, secondary_link)
    }

    /// ARCHITECTURE section 9.1 -- the CONTROL for the two tests below: over
    /// lending links a batch frame opens in the slot of the link its conduit
    /// routes to and leaves there as that slot.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    #[test]
    fn a_batch_frame_of_an_aggregate_leaves_as_its_routed_links_slot() {
        use wz_session_core::qos::Priority;
        let (primary, _secondary, high, low) = joined_lending_pair();
        primary.batch_start().expect("batch_start");
        primary
            .send_push_literal_qos("b/high", b"H", true, Priority::RealTime)
            .expect("batched send");
        assert_eq!(
            high.outstanding(),
            1,
            "the open frame holds a slot of its link"
        );
        primary.batch_stop().expect("batch_stop");
        assert_eq!(
            (
                high.inner.frame_count(),
                LendingRecorder::count(&high.by_slot)
            ),
            (1, 1),
            "the frame left the high link as its slot"
        );
        assert_eq!(low.inner.frame_count(), 0);
        assert_eq!((high.outstanding(), low.outstanding()), (0, 0));
        assert_eq!(primary.batch_lend_counts().slot_frames, 1);
    }

    /// ARCHITECTURE section 9.1 -- the conduit moves to the other link while its
    /// frame is open in the first link's slot: the frame is copied out, the slot
    /// goes back to the link that lent it, and the bytes take the route the heap
    /// stage's frame would take, counted `moved_to_heap`.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    #[test]
    fn a_batch_frame_whose_conduit_moves_leaves_on_the_new_route_and_its_slot_returns() {
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;
        let (primary, secondary, high, low) = joined_lending_pair();
        primary.batch_start().expect("batch_start");
        primary
            .send_push_literal_qos("b/move", b"M", true, Priority::RealTime)
            .expect("batched send");
        assert_eq!(
            high.outstanding(),
            1,
            "CONTROL: opened in the high link's slot"
        );
        // Swap the bands: RealTime now routes to the other link.
        primary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::DataHigh,
            Priority::Background,
        )));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::InteractiveLow,
        )));
        primary.batch_stop().expect("batch_stop");
        assert_eq!(
            high.inner.frame_count(),
            0,
            "not on the link that lent the slot"
        );
        assert_eq!(
            LendingRecorder::count(&high.aborts),
            1,
            "whose slot came back"
        );
        assert_eq!(
            (
                low.inner.frame_count(),
                LendingRecorder::count(&low.by_slot)
            ),
            (1, 0),
            "the frame took the new route, as bytes"
        );
        assert_eq!((high.outstanding(), low.outstanding()), (0, 0));
        assert_eq!(primary.batch_lend_counts().moved_to_heap, 1);
    }

    /// A frame whose conduit moved while it was open in the first link's slot, and which the
    /// link its conduit routes to now cannot begin yet, is kept in its place, not lost: nothing
    /// reaches either link, the lender's slot is back, and the session's offer of what its
    /// conduits keep hands the frame to the new route once that link can begin it. Turned red by
    /// a moved frame handed to the new link whether or not it can begin it (`send_wire`), which
    /// that link writes at once.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    #[test]
    fn a_moved_frame_the_new_link_cannot_begin_yet_is_kept_for_it() {
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;
        let (primary, secondary, high, low) = joined_lending_pair();
        primary.batch_start().expect("batch_start");
        primary
            .send_push_literal_qos("b/kept", b"K", true, Priority::RealTime)
            .expect("batched send");
        assert_eq!(
            high.outstanding(),
            1,
            "CONTROL: opened in the high link's slot"
        );
        primary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::DataHigh,
            Priority::Background,
        )));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::InteractiveLow,
        )));
        low.busy.store(true, std::sync::atomic::Ordering::SeqCst);
        primary.batch_stop().expect("batch_stop");
        assert_eq!(
            (high.inner.frame_count(), low.inner.frame_count()),
            (0, 0),
            "kept: on neither link yet"
        );
        assert_eq!((high.outstanding(), low.outstanding()), (0, 0));
        assert_eq!(primary.batch_lend_counts().moved_to_heap, 1);
        low.busy.store(false, std::sync::atomic::Ordering::SeqCst);
        primary.offer_kept();
        assert_eq!(
            (high.inner.frame_count(), low.inner.frame_count()),
            (0, 1),
            "the kept frame took the new route"
        );
    }

    /// ARCHITECTURE section 9.1 -- the link that lent an open frame's slot leaves
    /// the aggregate: the frame moves to the heap stage first, the slot goes back
    /// with the link, and the surviving link carries the frame at the flush.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "transport-batching"
    ))]
    #[test]
    fn a_link_leaving_mid_window_hands_its_open_frame_to_the_heap_stage() {
        use wz_session_core::qos::Priority;
        let (primary, _secondary, high, low) = joined_lending_pair();
        primary.batch_start().expect("batch_start");
        primary
            .send_push_literal_qos("b/leave", b"L", true, Priority::RealTime)
            .expect("batched send");
        assert_eq!(
            high.outstanding(),
            1,
            "CONTROL: opened in the high link's slot"
        );
        assert_eq!(primary.del_link(&primary.link), 1, "one link survives");
        assert_eq!(
            high.outstanding(),
            0,
            "the leaving link's slot came back at once"
        );
        assert_eq!(LendingRecorder::count(&high.aborts), 1);
        primary.batch_stop().expect("batch_stop");
        assert_eq!(high.inner.frame_count(), 0);
        assert_eq!(
            (
                low.inner.frame_count(),
                LendingRecorder::count(&low.by_slot)
            ),
            (1, 0),
            "the survivor carried the frame, from the heap stage"
        );
        assert_eq!(primary.batch_lend_counts().moved_to_heap, 1);
    }

    /// R311y217 — the full-tier tie-break: among links whose bands BOTH cover the
    /// priority, the SMALLEST (most specific) band wins (zenoh tx.rs:56, strict
    /// `>` -> stable first-seen on equal width, no flap). primary = wide band
    /// `[Control..=Background]` (width 8), secondary = narrow
    /// `[InteractiveHigh..=InteractiveLow]` (width 2); a Put at InteractiveHigh,
    /// covered by BOTH, rides the NARROW link.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close"
    ))]
    #[test]
    fn multilink_priority_select_prefers_narrowest_band() {
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;

        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();
        primary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::Background,
        )));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::InteractiveHigh,
            Priority::InteractiveLow,
        )));

        primary
            .send_push_literal_qos("tie/x", b"x", true, Priority::InteractiveHigh)
            .expect("send at a doubly-covered priority");
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "the narrower (more specific) band wins the full-tier tie-break"
        );
        assert_eq!(
            primary_driver.frame_count(),
            0,
            "the wide-band link did NOT win despite also covering the priority"
        );
    }

    /// R311y514 — the band that routes egress is the NEGOTIATED one, not the
    /// staged offer. zenoh rebuilds the link config from the handshake outcome on
    /// BOTH sides (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `let o_link = link_unicast.reconfigure(` and
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs`
    /// @ `let a_link = link_unicast.reconfigure(`, each fed
    /// `priorities: state.transport.ext_qos.priorities()`), and that same
    /// `link.config.priorities` is the input to the egress `select`
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs`
    /// @ `ps.filter(|ps| ps.contains(&priority))`). So a band the containment
    /// narrowed must stop attracting the priorities it gave up.
    ///
    /// The discriminator is the WIDTH tie-break: the secondary here covers every
    /// priority, so it wins Background only once the primary stops covering it.
    /// Without the write-back the primary keeps its pre-handshake band, still
    /// covers Background, and — being the narrower of the two — still wins.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "session-extqos",
        feature = "codec-init-body"
    ))]
    #[test]
    fn the_negotiated_band_narrows_egress_selection() {
        use wz_session_core::extqos::{encode_qos_link_ext, qos_state_to_u64, QosLinkState};
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;

        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();

        // The primary declares [DataHigh..=Background] (width 4) as BOTH its wire
        // offer and its egress band — the way a zenoh endpoint's `prio=` metadata
        // is one field feeding both halves.
        let offered = LinkPriorityRange::new(Priority::DataHigh, Priority::Background);
        primary.set_qos_link_metadata(QosLinkState {
            priorities: Some(offered),
            reliability: None,
        });
        primary.set_link_priority_range(Some(offered));
        // The secondary covers EVERYTHING (width 8), so it loses every width
        // tie-break the primary is still in.
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::Background,
        )));

        // CALIBRATION — before the merge, Background rides the PRIMARY (it covers,
        // and is narrower). Without this leg the post-merge assertion could hold
        // for a reason that has nothing to do with the negotiation.
        primary
            .send_push_literal_qos("band/pre", b"p", true, Priority::Background)
            .expect("pre-negotiation send");
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "pre-merge, the offered band covers Background and is the narrower link"
        );
        assert_eq!(secondary_driver.frame_count(), 0, "not the wide link yet");

        // The ACCEPTOR merge (`is_ack = false`, zenoh `recv_init_syn`): the
        // initiator declares [DataHigh..=Data], a SUBSET, so the negotiated band
        // becomes the initiator's.
        let theirs = QosLinkState {
            priorities: Some(LinkPriorityRange::new(Priority::DataHigh, Priority::Data)),
            reliability: None,
        };
        primary
            .negotiate_qos_link_against_peer(
                false,
                &[encode_qos_link_ext(qos_state_to_u64(&theirs))],
            )
            .expect("a subset band negotiates");
        assert_eq!(
            primary.qos_link_metadata().priorities,
            theirs.priorities,
            "the acceptor adopts the initiator's narrower band"
        );

        // Background is now OUTSIDE the negotiated band: the primary must stop
        // taking it, leaving the secondary as the only covering link.
        primary
            .send_push_literal_qos("band/out", b"o", true, Priority::Background)
            .expect("out-of-band send");
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "a priority the negotiated band gave up routes to the other link"
        );
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "the primary took no second frame — its band no longer covers Background"
        );

        // ...and a priority still INSIDE the negotiated band stays on the primary:
        // the band was NARROWED, not cleared.
        primary
            .send_push_literal_qos("band/in", b"i", true, Priority::Data)
            .expect("in-band send");
        assert_eq!(
            primary_driver.frame_count(),
            2,
            "a priority inside the negotiated band still rides the primary"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "the wide link is untouched by the in-band send"
        );
    }

    /// R311y514 — the RELIABILITY half of the same write-back. zenoh reconfigures
    /// the link with `reliability: state.transport.ext_qos.reliability()` in the
    /// same struct literal as the band, and `select` matches on it BEFORE any
    /// band comparison (`tx.rs:85-87`). So an undeclared side that inherits the
    /// peer's reliability class must change which conduit the link serves.
    ///
    /// Isolated from the band half on purpose: the peer here declares reliability
    /// ONLY, so the merged band stays the one the primary declared. What moves
    /// the traffic is the reliability class, nothing else. R2941 — the primary's
    /// band is staged as its offer (one field), so the merge keeps it.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "session-extqos",
        feature = "codec-init-body"
    ))]
    #[test]
    fn the_negotiated_reliability_reclasses_the_link() {
        use wz_session_core::extqos::{encode_qos_link_ext, qos_state_to_u64, QosLinkState};
        use wz_session_core::qos::Priority;
        use wz_session_core::reliability::Reliability;
        use wz_session_core::session_actions::LinkPriorityRange;

        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();
        // Both links start in the RELIABLE class (`joined_qos_pair`); the primary
        // carries the narrower band so it wins every full-tier tie-break it enters.
        let declared = LinkPriorityRange::new(Priority::DataHigh, Priority::Background);
        primary.set_qos_link_metadata(QosLinkState {
            priorities: Some(declared),
            reliability: None,
        });
        primary.set_link_priority_range(Some(declared));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::Background,
        )));

        // CALIBRATION — a RELIABLE Put rides the primary today.
        primary
            .send_push_literal_qos("rel/pre", b"p", true, Priority::Background)
            .expect("pre-negotiation reliable send");
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "reliable Put on the primary"
        );
        assert_eq!(secondary_driver.frame_count(), 0, "not the wide link");

        // The peer declares BEST-EFFORT and no band; this side declared neither,
        // so it INHERITS both — merged reliability = BestEffort, band still None.
        let theirs = QosLinkState {
            priorities: None,
            reliability: Some(Reliability::BestEffort),
        };
        primary
            .negotiate_qos_link_against_peer(
                false,
                &[encode_qos_link_ext(qos_state_to_u64(&theirs))],
            )
            .expect("an undeclared side inherits the peer's reliability");
        assert_eq!(
            primary.qos_link_metadata().reliability,
            Some(Reliability::BestEffort),
            "the merge inherited the peer's class"
        );

        // The primary now serves the BEST-EFFORT conduit, so a reliable Put must
        // leave it for the secondary, which is still in the reliable class.
        primary
            .send_push_literal_qos("rel/post", b"o", true, Priority::Background)
            .expect("post-negotiation reliable send");
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "the reliable conduit moved to the link still in that class"
        );
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "the primary took no second reliable frame"
        );

        // ...and the best-effort conduit is now the primary's: the class was
        // REASSIGNED, not disabled.
        primary
            .send_push_literal_qos("rel/be", b"b", false, Priority::Background)
            .expect("best-effort send");
        assert_eq!(
            primary_driver.frame_count(),
            2,
            "the primary serves the class it negotiated into"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "the secondary is untouched"
        );
    }

    /// R2941 — the band is ONE field: what the link DECLARED survives a peer that
    /// declares nothing, because the merge keeps it, and a band nobody declared
    /// does not route at all, because the negotiation's outcome is the only
    /// thing that writes the egress band. Upstream reconfigures the link from
    /// the negotiated state (`io/zenoh-transport/src/unicast/establishment/accept.rs`
    /// @ `let a_link = link_unicast.reconfigure(`), so a `None` outcome leaves no
    /// band there either.
    ///
    /// Both halves in one test so neither can pass by the other's mechanism: the
    /// declared-band leg reds if the merge dropped the offer, the undeclared leg
    /// reds if an unadvertised band were kept (the pre-R2941 rule, which skipped a
    /// `None` outcome to preserve a band written behind the negotiation's back).
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "session-extqos",
        feature = "codec-init-body"
    ))]
    #[test]
    fn only_a_declared_band_outlives_a_metadata_less_peer() {
        use wz_session_core::extqos::{encode_qos_ext, QosLinkState};
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;

        let low = LinkPriorityRange::new(Priority::DataHigh, Priority::Background);
        let wide = LinkPriorityRange::new(Priority::Control, Priority::Background);

        // DECLARED: the primary's band is its offer as well as its egress band.
        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();
        primary.set_qos_link_metadata(QosLinkState {
            priorities: Some(low),
            reliability: None,
        });
        primary.set_link_priority_range(Some(low));
        secondary.set_link_priority_range(Some(wide));
        primary
            .negotiate_qos_link_against_peer(false, &[encode_qos_ext()])
            .expect("a metadata-less QoS peer negotiates");
        assert_eq!(
            primary.qos_link_metadata().priorities,
            Some(low),
            "the merge kept the band this link declared"
        );
        primary
            .send_push_literal_qos("declared/band", b"d", true, Priority::Background)
            .expect("post-negotiation send");
        assert_eq!(
            primary_driver.frame_count(),
            1,
            "the declared band still routes Background to the narrower link"
        );
        assert_eq!(
            secondary_driver.frame_count(),
            0,
            "the wide link did not take it"
        );

        // UNDECLARED: the same egress band, written with no offer behind it.
        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();
        primary.set_link_priority_range(Some(low));
        secondary.set_link_priority_range(Some(wide));
        primary
            .negotiate_qos_link_against_peer(false, &[encode_qos_ext()])
            .expect("a metadata-less QoS peer negotiates");
        assert_eq!(
            primary.qos_link_metadata().priorities,
            None,
            "nothing was declared on either end"
        );
        primary
            .send_push_literal_qos("undeclared/band", b"u", true, Priority::Background)
            .expect("post-negotiation send");
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "an undeclared band no longer routes: the covering link takes Background"
        );
        assert_eq!(
            primary_driver.frame_count(),
            0,
            "the band-less link lost the full tier"
        );
    }

    /// R2941 — a NoQoS handshake leaves no band, as upstream's does: either side
    /// being NoQoS overwrites the ext state with `State::NoQoS`
    /// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs`
    /// @ `*state_self = State::NoQoS.into();`) and the reconfigure builds the
    /// link's config from it. Before R2941 this path returned before the
    /// write-back, so a declared band kept restricting egress on a session that
    /// negotiated no QoS at all.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close",
        feature = "session-extqos",
        feature = "codec-init-body"
    ))]
    #[test]
    fn a_noqos_peer_leaves_the_link_no_band() {
        use wz_session_core::extqos::QosLinkState;
        use wz_session_core::qos::Priority;
        use wz_session_core::session_actions::LinkPriorityRange;

        let low = LinkPriorityRange::new(Priority::DataHigh, Priority::Background);
        let (primary, secondary, primary_driver, secondary_driver) = joined_qos_pair();
        primary.set_qos_link_metadata(QosLinkState {
            priorities: Some(low),
            reliability: None,
        });
        primary.set_link_priority_range(Some(low));
        secondary.set_link_priority_range(Some(LinkPriorityRange::new(
            Priority::Control,
            Priority::Background,
        )));

        // The peer's Init carries no QoS ext at all.
        primary
            .negotiate_qos_link_against_peer::<&ExtEntryOwned>(false, &[])
            .expect("a NoQoS peer is not an error");
        assert_eq!(
            primary.qos_link_metadata(),
            QosLinkState::default(),
            "a NoQoS session reports no metadata"
        );
        primary
            .send_push_literal_qos("noqos/band", b"n", true, Priority::Background)
            .expect("post-negotiation send");
        assert_eq!(
            secondary_driver.frame_count(),
            1,
            "the band the link declared no longer restricts egress"
        );
        assert_eq!(
            primary_driver.frame_count(),
            0,
            "the band-less link lost the full tier"
        );
    }

    /// R2943 — an undeclared link is in its PROTOCOL's class, as upstream's is
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs`
    /// @ `.unwrap_or(Reliability::from(tl.link.link.is_reliable())),`): a UDP
    /// link and a TCP link in one aggregate, nothing declared on either, split
    /// the best-effort and the reliable channel between them.
    ///
    /// The primary is the UDP link, so it is also the first live link. Reds when
    /// the class is not read off the link's kind: with no class, both links fall
    /// to the any tier and the reliable Put rides the first live link too, which
    /// is what the pre-R2943 "no preference" default did.
    #[cfg(all(
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close"
    ))]
    #[test]
    fn an_undeclared_link_is_in_its_protocols_class() {
        use wz_session_core::link::LinkKind;
        use wz_session_core::qos::Priority;

        let (primary, _secondary, udp_driver, tcp_driver) =
            joined_qos_pair_over(LinkKind::Udp, LinkKind::Tcp);

        primary
            .send_push_literal_qos("class/be", b"b", false, Priority::DEFAULT)
            .expect("best-effort send");
        assert_eq!(
            udp_driver.frame_count(),
            1,
            "the best-effort Put rode the UDP link"
        );
        assert_eq!(tcp_driver.frame_count(), 0, "not the TCP link");

        primary
            .send_push_literal_qos("class/rel", b"r", true, Priority::DEFAULT)
            .expect("reliable send");
        assert_eq!(
            tcp_driver.frame_count(),
            1,
            "the reliable Put rode the TCP link, though the UDP link is the first live one"
        );
        assert_eq!(
            udp_driver.frame_count(),
            1,
            "the UDP link took nothing more"
        );
    }

    /// An aggregate of `extra + 1` recording links on the primary's core: the
    /// primary and one joined handle per extra link.
    fn aggregate_of(extra: usize) -> (Arc<SessionLinkActions>, Vec<Arc<SessionLinkActions>>) {
        let key = vec![0x0Au8, 0x0B, 0x0C, 0x0D];
        let (primary, _) = crate::test_fixtures::recording_actions();
        primary
            .core
            .fact_multilink_pubkey(|s| *s = Some(key.clone()));
        let joined = (0..extra)
            .map(|_| {
                let (secondary, _) = crate::test_fixtures::recording_actions();
                secondary
                    .core
                    .fact_multilink_pubkey(|s| *s = Some(key.clone()));
                match join_link(&primary, &secondary, extra + 1) {
                    JoinOutcome::Joined(handle) => handle,
                    _ => panic!("every link joins the aggregate"),
                }
            })
            .collect();
        (primary, joined)
    }

    /// A session-scope Close on one link deletes the transport: the deletion is
    /// owed once to every OTHER link of the aggregate, and never to the link the
    /// Close arrived on, which ends by that Close.
    #[test]
    fn a_deleted_transport_is_owed_once_to_every_other_link() {
        let (primary, joined) = aggregate_of(1);
        let other = &joined[0];
        assert!(!other.transport_deleted(), "nothing is deleted yet");
        assert!(!other.take_transport_deleted());

        primary.peer_deleted_transport();
        assert!(primary.transport_deleted() && other.transport_deleted());
        assert!(
            !primary.take_transport_deleted(),
            "the link the Close arrived on is not told again"
        );
        assert!(other.take_transport_deleted(), "the other link is told");
        assert!(!other.take_transport_deleted(), "once");
    }

    /// The other link's loop takes the deletion as a peer Close: an established
    /// link goes to `Closed` and writes no Close frame of its own, as upstream's
    /// delete closes its remaining links without one.
    #[test]
    fn the_other_link_ends_as_on_a_peer_close() {
        use crate::session_fsm_unicast::{
            SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
        };

        let (primary, joined) = aggregate_of(1);
        let other = &joined[0];
        let mut engine = crate::session_glue::new_session_engine(other);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in [
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ] {
            engine.process_event(event);
        }
        assert_eq!(engine.get_current_state(), S::Established);
        assert!(
            !wz_session_core::drive::check_out_of_band(
                other,
                &mut engine,
                &mut wz_session_core::driver_loop::Unread
            ),
            "nothing asked of the session yet"
        );

        primary.peer_deleted_transport();
        assert!(wz_session_core::drive::check_out_of_band(
            other,
            &mut engine,
            &mut wz_session_core::driver_loop::Unread
        ));
        assert_eq!(engine.get_current_state(), S::Closed);
        assert_eq!(other.trace_snapshot().send_close_frame_with_reason, 0);
        assert!(
            !wz_session_core::drive::check_out_of_band(
                other,
                &mut engine,
                &mut wz_session_core::driver_loop::Unread
            ),
            "the deletion is raised once"
        );
    }

    /// Every link's loop parked on the shared core is woken by the deletion, not
    /// only the one that parked last; the loop of the link the Close arrived on
    /// is not left owing it.
    #[test]
    fn a_deleted_transport_wakes_every_parked_loop() {
        use std::future::Future;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::task::{Context, Wake, Waker};

        struct Count(AtomicUsize);
        impl Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let (primary, joined) = aggregate_of(2);
        let counts: Vec<Arc<Count>> = (0..2)
            .map(|_| Arc::new(Count(AtomicUsize::new(0))))
            .collect();
        for (link, count) in joined.iter().zip(&counts) {
            let waker = Waker::from(count.clone());
            let mut cx = Context::from_waker(&waker);
            let mut parked = std::pin::pin!(link.out_of_band_signalled());
            assert!(parked.as_mut().poll(&mut cx).is_pending());
        }

        primary.peer_deleted_transport();
        for count in &counts {
            assert_eq!(
                count.0.load(Ordering::SeqCst),
                1,
                "each parked loop is woken"
            );
        }
        let mut cx = Context::from_waker(Waker::noop());
        for link in &joined {
            let mut owed = std::pin::pin!(link.out_of_band_signalled());
            assert!(
                owed.as_mut().poll(&mut cx).is_ready(),
                "the deletion is owed"
            );
        }
        let mut receiver = std::pin::pin!(primary.out_of_band_signalled());
        assert!(receiver.as_mut().poll(&mut cx).is_pending());
        let mut session_only = std::pin::pin!(primary.core.out_of_band.signalled());
        assert!(
            session_only.as_mut().poll(&mut cx).is_pending(),
            "the session's own requests do not count the deletion"
        );
    }
}
