// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311eg — peer-advertised InitSyn capability snapshot lifted from
//! `wz-runtime-tokio::session_glue`.
//!
//! Pure no_std + no_alloc value type (three integer fields, `Copy`) plus
//! its `from_init_body` decoder, so it sits on the runtime-agnostic side
//! alongside [`crate::qos`] / [`crate::close_reason`] /
//! [`crate::action_trace`]. The Accepting side reads an InitSyn's `sn_res`
//! byte + optional `batch_size` into this struct to drive the InitAck
//! response capabilities; an MCU profile decodes the same wire fields
//! with the same typed API as the tokio AP profile.
//!
//! R311kl — the decoder is UNGATED: peer `batch_size` honoring is core
//! transport, zenoh-pico parity (the `param->_batch_size` min adoption
//! and the TX wbuf sizing live outside every `Z_FEATURE_BATCHING` gate,
//! unicast/transport.c:47 + 102 + 135-140; the feature gates only the
//! coalescing machinery, transport.c:35-38). The former R311cb
//! `transport-batching` gate here forced 65535 with the feature off,
//! which made the InitAck ENLARGE a smaller InitSyn advertisement and
//! foreign pico initiators rejected the session (R311fg finding) — the
//! root cause every wz-e2e-* binary worked around by pinning the
//! feature. `transport-batching` now gates exactly what pico's
//! `Z_FEATURE_BATCHING` gates: the TX coalescing window.
//! The live `inbound_peer_init_caps: R::Mutex<Option<PeerInitCaps>>` slot
//! is runtime-bound and stays in `session_glue.rs`, which keeps a
//! `pub use` re-export so the `crate::session_glue::PeerInitCaps`
//! callsites resolve unchanged. A DP3 leaf out of `session_glue.rs`.

/// The batch size a JOIN with its S flag clear states: upstream's
/// `batch_size::MULTICAST` (`commons/zenoh-protocol/src/transport/mod.rs` @
/// `pub const MULTICAST: BatchSize = 8_192;`) and zenoh-pico's
/// `_Z_DEFAULT_MULTICAST_BATCH_SIZE` (protocol/definitions/core.h:21).
///
/// A PROTOCOL constant, not a configuration default: pico's shipped
/// `Z_BATCH_MULTICAST_SIZE` is 2048, so a default-built pico sets S and states
/// its own. Defined here, beside the unicast default `decode_wire_caps`
/// applies, because the passive reader of a JOIN and the multicast participant
/// both need it and only this module is in every build.
pub const DEFAULT_MULTICAST_BATCH_SIZE: u16 = 8192;

/// What an opening session does with an InitAck whose batch size is larger
/// than the one its InitSyn advertised: the second rule wz's presets differ by
/// on a link's batch. An acceptor of either original answers with no larger a
/// batch than it was offered, so only a peer that does not follow its own
/// original sends one.
///
/// The resolutions are not part of this choice: both originals refuse an
/// InitAck that enlarges the sequence-number or request-id resolution, with
/// the close reason INVALID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WiderInitAckBatch {
    /// zenoh's: keep the session and use the smaller batch of the two, as for
    /// any InitAck
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `state.transport.batch_size = state.transport.batch_size.min(init_ack.batch_size);`).
    Adopt,
    /// zenoh-pico's: refuse the session as it refuses an enlarged resolution
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `if (iam._body._init._batch_size <= param->_batch_size) {`).
    Refuse,
}

/// Peer-advertised resolution + batch-size capabilities decoded from an
/// INIT body — the InitSyn and InitAck share the wire layout
/// (`wz_codecs::init_body`), so the Accepting side decodes the peer's
/// InitSyn advertisement and the Initiating side the acceptor's InitAck
/// final values through one constructor (R311kb). The S-bit
/// (`_Z_FLAG_T_INIT_S`) governs whether the resolution + batch-size
/// fields are present; absent fields fall back to the zenoh-pico
/// defaults (`_z_t_msg_decode` with the S flag clear,
/// zenoh-pico/src/protocol/codec/transport.c:267-269 — falls back to
/// `_Z_DEFAULT_RESOLUTION_SIZE = 2` and
/// `_Z_DEFAULT_UNICAST_BATCH_SIZE = 65535`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerInitCaps {
    pub seq_num_res: u8,
    pub req_id_res: u8,
    pub batch_size: u16,
}

/// The `sn_res` byte an INIT with its S flag clear states: `_Z_DEFAULT_RESOLUTION_SIZE = 2` for
/// both resolutions.
const DEFAULT_SN_RES: u8 = 2 | (2 << 2);

/// Decode the raw wire advertisement out of an INIT body — the packed
/// `sn_res` byte (`(seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)`,
/// zenoh-pico transport.c:196-197) and the `batch_size`, the pair the one
/// S flag carries, with the S-bit-clear defaults applied (`_Z_DEFAULT_RESOLUTION_SIZE = 2`,
/// `_Z_DEFAULT_UNICAST_BATCH_SIZE = 65535`). Returns
/// `(seq_num_res, req_id_res, batch_size)` exactly as the peer put them
/// on the wire: [`PeerInitCaps::from_init_body`] layers the defensive
/// 0-normalization on top, and [`init_ack_exceeds_advertisement`]
/// validates against the unprojected values (a wire 0 must compare as
/// 0, not as the normalized 65535 ceiling).
fn decode_wire_caps(s: Option<(u8, u16)>) -> (u8, u8, u16) {
    let (sn_res, batch_size) = s.unwrap_or((DEFAULT_SN_RES, 65535));
    (sn_res & 0x03, (sn_res >> 2) & 0x03, batch_size)
}

/// R311kc — initiator-side InitAck params validation predicate, the
/// zenoh-pico `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION` rejection condition
/// (unicast/transport.c:123-140): every InitAck size parameter must be
/// **less than or equal to** the value the initiator advertised in its
/// InitSyn ("Any of the size parameters in the InitAck must be less or
/// equal than the one in the InitSyn"). A peer that ENLARGES
/// `seq_num_res` or `req_id_res` returns `true` here and the dispatcher
/// rejects the session instead of adopting the value, as both originals do.
/// An enlarged `batch_size` returns `true` only under
/// [`WiderInitAckBatch::Refuse`], zenoh-pico's rule; under zenoh's
/// [`WiderInitAckBatch::Adopt`] the session keeps it and the `min()`
/// negotiation uses the smaller batch.
///
/// Compares the RAW wire advertisement (S-bit-clear defaults applied via
/// `decode_wire_caps`), not the projection `PeerInitCaps::
/// from_init_body` stores: its defensive 0-normalization turns a wire 0
/// into the 65535 ceiling, which would falsify exactly the comparison
/// this predicate exists to make (a non-conforming peer's literal 0
/// conforms to any advertisement; a normalized 65535 rarely does).
pub fn init_ack_exceeds_advertisement(
    own_seq_num_res: u8,
    own_req_id_res: u8,
    own_batch_size: u16,
    wider_batch: WiderInitAckBatch,
    s: Option<(u8, u16)>,
) -> bool {
    let (peer_seq, peer_req, peer_batch) = decode_wire_caps(s);
    let batch_refused = wider_batch == WiderInitAckBatch::Refuse && peer_batch > own_batch_size;
    peer_seq > own_seq_num_res || peer_req > own_req_id_res || batch_refused
}

impl PeerInitCaps {
    /// The SN resolution both ends use: the smaller of this node's own and the peer's
    /// advertisement, this node's own while no advertisement has arrived. The one formula
    /// behind the negotiated SN ring, for a caller that has read the peer's caps already.
    pub const fn negotiated_seq_num_res(own: u8, peer: Option<Self>) -> u8 {
        match peer {
            Some(p) if p.seq_num_res < own => p.seq_num_res,
            _ => own,
        }
    }

    /// Decode the INIT-body pair of the `sn_res` byte and the `batch_size`
    /// per the init_body codec (parent.S=1 carries both,
    /// parent.S=0 falls back to defaults; the layout is shared by
    /// InitSyn and InitAck). The `sn_res` byte is packed
    /// `(seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)`
    /// per zenoh-pico transport.c:196-197.
    pub fn from_init_body(s: Option<(u8, u16)>) -> Self {
        // R311kj — ONE wire decoder: the raw triple comes from
        // [`decode_wire_caps`] (S-clear defaults applied), and this
        // constructor layers ONE projection on top: a wire 0
        // normalizes to the 65535 ceiling defensively. wz itself never
        // emits 0 any more (`SessionInitParams::effective_batch_size`
        // is the advertisement SSOT), so a 0 here is a pre-R311kj wz
        // or a non-conforming peer, and "unset" beats a zero TX
        // budget. R311kl — the honoring itself is unconditional (core
        // transport, pico parity); see the module doc.
        let (seq_num_res, req_id_res, wire_batch) = decode_wire_caps(s);
        let batch_size = match wire_batch {
            0 => 65535,
            n => n,
        };
        Self {
            seq_num_res,
            req_id_res,
            batch_size,
        }
    }

    /// The size parameters a JOIN states, its S-clear defaults applied.
    ///
    /// A JOIN packs `sn_res` as an Init does, and its S flag gates the same two
    /// fields, but a clear S means the MULTICAST batch size and not the unicast
    /// one: upstream's decoder starts from `batch_size::MULTICAST`
    /// (`commons/zenoh-codec/src/transport/join.rs` @ `let mut batch_size = batch_size::MULTICAST.to_le_bytes();`),
    /// pico's from `_Z_DEFAULT_MULTICAST_BATCH_SIZE`. A JOIN states these rather
    /// than negotiating them: a receiver whose own differ ignores the JOIN
    /// (`io/zenoh-transport/src/multicast/rx.rs` @ `if join.resolution != self.manager.config.resolution {`).
    /// A wire batch size of 0 is normalized as [`Self::from_init_body`] does.
    pub fn from_join_body(s: Option<(u8, u16)>) -> Self {
        Self::from_init_body(Some(
            s.unwrap_or((DEFAULT_SN_RES, DEFAULT_MULTICAST_BATCH_SIZE)),
        ))
    }

    /// Re-pack the two resolutions into the INIT-body `sn_res` byte.
    ///
    /// R2769 — the inverse of the `& 0x03` / `>> 2` pair in
    /// `decode_wire_caps`, and it lives HERE for the reason that function's
    /// own note gives about being ONE wire decoder: a caller that needed the
    /// packed byte back would otherwise spell the layout a second time, and a
    /// second spelling of a wire layout is the defect rather than the
    /// convenience. The accept cookie is the first caller — it carries the
    /// peer's advertisement as the byte the peer sent, not as two fields wz
    /// happens to store.
    ///
    /// ⚠ NOT A ROUND TRIP THROUGH [`PeerInitCaps::from_init_body`] IN
    /// GENERAL, and saying so is the point: that constructor normalizes a
    /// wire `batch_size` of 0 to 65535 on purpose, and it substitutes the
    /// S-clear defaults for an ABSENT byte. This re-packs only what the two
    /// resolution fields hold, which for any byte the wire actually carried
    /// is that byte back — `the_packed_byte_round_trips_every_wire_value`
    /// drives all 256.
    pub fn sn_res_byte(&self) -> u8 {
        (self.seq_num_res & 0x03) | ((self.req_id_res & 0x03) << 2)
    }
}

// ── R311kc init-ack params validation truth table (feature-independent:
//    the predicate compares raw wire values, so it runs in every lane) ──
#[cfg(test)]
mod init_ack_validation_tests {
    use super::*;

    /// Equal-to-advertisement InitAck passes — the conforming acceptor
    /// echoes capped values, and `min()` adoption proceeds.
    #[test]
    fn init_ack_equal_caps_pass() {
        // own seq=1 req=2 batch=1024; peer echoes exactly that.
        let s = Some((0x09, 1024)); // seq 1 | (req 2 << 2)
        assert!(!init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            WiderInitAckBatch::Refuse,
            s
        ));
        // strictly smaller also passes (acceptor capped further down).
        assert!(!init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            WiderInitAckBatch::Refuse,
            Some((0x04, 512))
        ));
    }

    /// Each field independently triggers the rejection — pico checks the
    /// three parameters separately (unicast/transport.c:123-140).
    #[test]
    fn init_ack_each_enlarged_field_rejects() {
        // seq_num_res enlarged: peer seq 2 > own 1.
        assert!(init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            WiderInitAckBatch::Refuse,
            Some((0x0A, 1024))
        ));
        // req_id_res enlarged: peer req 3 > own 2.
        assert!(init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            WiderInitAckBatch::Refuse,
            Some((0x0D, 1024))
        ));
        // batch_size enlarged: peer 2048 > own 1024.
        assert!(init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            WiderInitAckBatch::Refuse,
            Some((0x09, 2048))
        ));
    }

    /// zenoh's rule keeps a session whose InitAck names the larger batch, and
    /// still refuses an enlarged resolution: only the batch is the choice.
    #[test]
    fn init_ack_wider_batch_is_adopted_under_zenohs_rule() {
        let adopt = WiderInitAckBatch::Adopt;
        // batch_size enlarged: peer 2048 > own 1024, kept.
        assert!(!init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            adopt,
            Some((0x09, 2048))
        ));
        // S-clear: the default 65535 > own 1024, kept.
        assert!(!init_ack_exceeds_advertisement(2, 2, 1024, adopt, None));
        // seq_num_res enlarged: peer seq 2 > own 1, refused under either rule.
        assert!(init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            adopt,
            Some((0x0A, 1024))
        ));
        // req_id_res enlarged: peer req 3 > own 2, refused under either rule.
        assert!(init_ack_exceeds_advertisement(
            1,
            2,
            1024,
            adopt,
            Some((0x0D, 1024))
        ));
    }

    /// S-bit-clear InitAck decodes to the pico defaults (2 / 2 / 65535)
    /// before the comparison — exactly the values `_z_t_msg_decode` falls
    /// back to, so a defaults-vs-defaults handshake passes and a
    /// smaller-than-default advertisement rejects the silent fallback.
    #[test]
    fn init_ack_s_clear_defaults_compared() {
        // own advertised the defaults: peer's S-clear reply conforms.
        assert!(!init_ack_exceeds_advertisement(
            2,
            2,
            65535,
            WiderInitAckBatch::Refuse,
            None
        ));
        // own advertised seq_num_res=1: an S-clear reply means the peer
        // adopted the DEFAULT 2 > 1 — non-conforming, reject.
        assert!(init_ack_exceeds_advertisement(
            1,
            2,
            65535,
            WiderInitAckBatch::Refuse,
            None
        ));
        // own advertised batch 1024: S-clear default 65535 > 1024, reject.
        assert!(init_ack_exceeds_advertisement(
            2,
            2,
            1024,
            WiderInitAckBatch::Refuse,
            None
        ));
    }
}

// ── R311kl core honoring (feature-independent) ──
//
// `from_init_body` honors the peer-advertised `batch_size` in EVERY
// build — the R311cb `transport-batching` gate here was removed because
// it broke foreign interop with the feature off (the InitAck enlarged a
// smaller InitSyn advertisement and pico rejected the session, R311fg).
// This replaces the retired OFF-arm NEG (`peer_batch_size_discarded_
// when_transport_batching_off`), which pinned exactly the projection
// R311kl removed; it runs ungated in the isolated
// `cargo test -p wz-session-core` lanes (C1c/d/e) AND the workspace
// lane, so the honoring is pinned on both sides of the feature.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_batch_size_honored_in_every_build() {
        // sn_res 0x09 = seq 1 | (req 2 << 2); peer advertises batch 1024.
        let caps = PeerInitCaps::from_init_body(Some((0x09, 1024)));
        assert_eq!(caps.seq_num_res, 1, "packed sn_res decodes");
        assert_eq!(caps.req_id_res, 2, "packed sn_res decodes");
        assert_eq!(
            caps.batch_size, 1024,
            "peer-advertised batch_size is honored unconditionally \
             (core transport, pico parity — R311kl)"
        );
    }

    #[test]
    fn wire_zero_batch_size_normalizes_to_ceiling() {
        // R311kj defensive projection survives the R311kl ungate: a
        // non-conforming wire 0 must not become a zero TX budget.
        let caps = PeerInitCaps::from_init_body(Some((0x09, 0)));
        assert_eq!(caps.batch_size, 65535, "wire 0 = unset, not a 0 budget");
    }

    /// R2769 — every byte the wire can carry survives decode and re-pack.
    ///
    /// The POPULATION IS ALL 256, not a sample: the packing is two masks and
    /// a shift, and the only way a hand-written inverse is wrong is at a bit
    /// pattern nobody thought to try. Driving the whole domain costs nothing
    /// and removes the question.
    ///
    /// ⚠ The top four bits are NOT carried, and that is the wire's rule
    /// rather than a loss here: `decode_wire_caps` reads bits 0-1 and 2-3 and
    /// the rest are unassigned, so the re-pack answers with them cleared.
    /// That is asserted rather than glossed.
    #[test]
    fn the_packed_byte_round_trips_every_wire_value() {
        for b in 0u8..=255 {
            let caps = PeerInitCaps::from_init_body(Some((b, 1024)));
            assert_eq!(
                caps.sn_res_byte(),
                b & 0x0F,
                "byte {b:#04x} did not survive decode and re-pack"
            );
        }
    }

    /// An ABSENT byte re-packs as the S-clear defaults, not as zero.
    ///
    /// Anti-vacuity for the test above, which only ever hands the decoder a
    /// `Some`: the defaults are `(2, 2)`, so the byte is `0b1010`. A re-pack
    /// that returned 0 for the absent case would pass every arm up there.
    #[test]
    fn an_absent_byte_repacks_as_the_declared_defaults() {
        let caps = PeerInitCaps::from_init_body(None);
        assert_eq!(caps.sn_res_byte(), 0b1010, "S-clear defaults are (2, 2)");
    }

    /// A JOIN's clear S flag differs from an Init's in the batch size alone; a
    /// JOIN that sets it is read as an Init is.
    #[test]
    fn an_s_clear_join_states_the_multicast_batch_size() {
        let caps = PeerInitCaps::from_join_body(None);
        assert_eq!(caps.sn_res_byte(), 0b1010);
        assert_eq!(caps.batch_size, DEFAULT_MULTICAST_BATCH_SIZE);
        let s = Some((0x09, 2048));
        assert_eq!(
            PeerInitCaps::from_join_body(s),
            PeerInitCaps::from_init_body(s)
        );
    }
}
