// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! SSOT for the Z_EXT_QOS establishment extension wire shape (`transport-qos`).
//!
//! zenoh negotiates the QoS transport (per-(priority,reliability) SN conduits)
//! via ext id `0x1` on the Init transport message, in ONE of two mutually
//! exclusive forms (`commons/zenoh-protocol/src/transport/init.rs`
//! @ `pub type QoSLink = zextz64!(0x1, false)`):
//!   - `pub type QoS = zextunit!(0x1, false)` — the presence-only UNIT form a
//!     peer with QoS enabled but NO per-link priority/reliability metadata sends;
//!   - `pub type QoSLink = zextz64!(0x1, false)` — the z64 form a peer with
//!     `#priorities=` / `#reliability=` endpoint metadata sends (the packed
//!     priority-range + reliability), NEVER alongside the unit.
//!
//! Both mean `is_qos = true` unless the `QoSLink` body says otherwise: a body of
//! `0` is `NoQoS`, as is the absence of BOTH forms
//! (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs`
//! @ `fn try_from_exts`). The capability is negotiated by AND of both sides — if
//! EITHER peer is `NoQoS` the result is `NoQoS` (the `else { NoQoS }` arm in
//! `recv_init_syn` / `recv_init_ack`).
//!
//! wz EMITS WHICHEVER FORM ITS OWN STATE SELECTS, the way zenoh's
//! `State::to_exts` does: the presence-only UNIT form (`0x1`, ENC_UNIT, no body
//! — byte-identical to what a default `qos`-on zenohd sends) while no per-link
//! band or reliability is staged, and the z64 `QoSLink` the moment EITHER is.
//! `encode_qos_ext_for` owns that choice, which is what makes the exclusivity
//! structural. Under `--no-default-features` the z64 half is compiled out with
//! `session-extqos` and the unit form is all there is.
//!
//! wz DECODE reads BOTH, the way upstream does, through `crate::extqos_offer`
//! (ungated, because the passive observer reads the same chains in builds that
//! have no QoS feature): [`peer_offered_qos`] is true for the unit form and for a
//! `QoSLink` whose body is not `NoQoS`, so a priority-configured zenohd
//! advertising `QoSLink` is read as `is_qos = true`, a body of `0` is read as
//! `NoQoS`, and the z64 body is length-skipped by the generic
//! `crate::ext_chain::decode_ext_chain` (no Init ext-chain desync). With only
//! `transport-qos` on, that is the whole of it and `is_qos` decides just
//! "per-priority conduits: `Priority::NUM` vs 1". `session-extqos` adds the
//! BODY's meaning: `qos_state_try_from_u64` reads the band and the reliability
//! bit out of it (from the same `crate::extqos_offer` reading, so the tag rule
//! is written once), the two merges below enforce the directional containment,
//! and `SessionLinkActions::apply_negotiated_qos_to_link` pushes the negotiated
//! outcome onto the link inputs `select_link` reads (R311y514).
//!
//! This module is the WIRE SHAPE and the negotiation ALGEBRA — the
//! `(0x1, ENC_UNIT, empty body)` envelope on Init, the presence projector the
//! establishment demux (`crate::drive::dispatch_datagram`) feeds the inbound
//! ext chain into, the z64 body's pack and unpack, and the two directional
//! merges mirroring zenoh's `recv_init_syn` / `recv_init_ack`. All of it is
//! pure: nothing here reads or writes session state. The per-session `is_qos`
//! and `qos_link` state, the offer staging into the Init role ext chains, the
//! `&=` merge, the application of a merged outcome to the link, and the QoS
//! conduit / Frame `ext_qos` data path live in
//! [`crate::session_actions`] / [`crate::drive`]. It mirrors the
//! [`crate::extlowlatency`] precedent (a distinct establishment ext on the same
//! Init carrier, its own SSOT because QoS is a distinct id-`0x1` slot).
//!
//! QoS exclusivity: zenoh forbids `is_qos && is_lowlatency`
//! (`io/zenoh-transport/src/unicast/manager.rs`
//! @ `'qos' and 'lowlatency' options are incompatible`). The guard lives
//! at the offer-injection point (`SessionLinkActions::set_qos_offer` refuses the
//! QoS offer when a lowlatency offer is already staged), NOT in this codec.

use crate::transport_profile::ExtEntryOwned;

#[cfg(feature = "session-extqos")]
use crate::extqos_offer::priority_try_from_wire;
use crate::unit_ext::encode_unit_ext;

/// Z_EXT_QOS ext id on the Init establishment message — zenoh
/// `commons/zenoh-protocol/src/transport/init.rs`
/// @ `pub type QoS = zextunit!(0x1, false)` (unit) XOR `zextz64!(0x1, false)`
/// (link). The establishment messages have their own ext id space (0x1 QoS,
/// 0x2 Shm, 0x3 Auth, 0x4 MultiLink, 0x5 LowLatency, 0x6 Compression,
/// 0x7 Patch).
pub const QOS_EXT_ID: u8 = crate::ext_header::establishment_ext_id::QOS;

/// Build the Z_EXT_QOS `ExtEntry`: the presence-only UNIT marker wz advertises
/// (the [`crate::unit_ext`] mechanism at the QoS id). zenoh
/// `State::QoS { priorities: None, reliability: None } -> Some(QoS::new())` =
/// `zextunit!(0x1)`; the surrounding `crate::ext_chain::encode_ext_chain`
/// applies the chain-continuation `Z` bit.
///
/// This is the UNIT half only. Which of the two forms a session actually puts on
/// the wire is `encode_qos_ext_for`'s decision, and it picks the z64 `QoSLink`
/// whenever a band or a reliability class is staged — call THAT from a stage
/// site, never this directly, or a configured band silently leaves the wire.
pub fn encode_qos_ext() -> ExtEntryOwned {
    encode_unit_ext(QOS_EXT_ID)
}

/// Project the peer's QoS capability from an establishment ext chain: `true`
/// iff the chain carries EITHER `zextunit!(0x1)` (header `0x01`) or
/// `zextz64!(0x1)` (`QoSLink`, header `0x21`) with a body that is not upstream's
/// `NoQoS`. The merge side (`SessionLinkActions::negotiate_qos_against_peer`)
/// ANDs this against the local offer, reproducing zenoh's "both sides QoS or
/// NoQoS" (`is_qos &= peer_offered`).
///
/// This is `crate::extqos_offer::offers_qos`, the one reading the passive
/// observer's fold uses too. A `QoSLink` of body `0` is NOT an offer, and a
/// chain upstream refuses (both forms, an invalid body) offers nothing; under
/// `session-extqos` the same refusal then aborts the handshake
/// (`peer_qos_ext_state`).
///
/// R311y505 — the two forms are named EXPLICITLY. They used to be accepted as
/// a side effect of matching on the 4-bit id field alone, which is a different
/// claim: it accepts anything at id 0x1 in any encoding, present or future. Here
/// the acceptance is deliberate and bounded, because zenoh's QoS genuinely IS a
/// dual ext whose two forms both mean "this peer does QoS"
/// (`commons/zenoh-protocol/src/transport/init.rs`
/// @ `pub type QoS = zextunit!(0x1, false);`, unit XOR z64 with superset/subset
/// containment).
///
/// That reasoning does NOT generalise, which is why the loose match had to go:
/// zenoh's `Shm` at id 0x2 is a ZBuf CHALLENGE, not a second spelling of a
/// capability marker, and reading it as one made wz negotiate SHM with a peer
/// that had issued a challenge wz cannot answer (measured against a real
/// `zenohd --features shared-memory`).
pub fn peer_offered_qos<E: crate::ext_view::ExtEntryView>(
    extensions: impl IntoIterator<Item = E>,
) -> bool {
    crate::extqos_offer::offers_qos(extensions)
}

// ---------------------------------------------------------------------------
// session-extqos (R311y506) — the z64 `QoSLink` form: per-link priority-range +
// reliability metadata, and the directional containment that negotiates it.
// ---------------------------------------------------------------------------

/// The encoded header of `init::ext::QoSLink` — `zextz64!(0x1, false)`, i.e.
/// id `0x1` with the Z64 encoding bits and no mandatory flag. Distinct from the
/// unit `QoS` header (`0x01`) in the ENCODING bits, which is exactly what makes
/// them two different extensions sharing one id field (see
/// [`crate::unit_ext::chain_has_ext_eid`]).
#[cfg(feature = "session-extqos")]
pub const QOS_LINK_EXT_HEADER: u8 = QOS_EXT_ID | crate::ext_header::EXT_ENC_Z64;

/// The per-link QoS metadata a peer advertises in the `QoSLink` body — the
/// payload half of zenoh's `State::QoS { priorities, reliability }`
/// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs`
/// @ `priorities: Option<PriorityRange>`).
///
/// The NoQoS/QoS discriminator itself is NOT duplicated here: wz already keeps
/// it as `SessionLinkActions::is_qos`, so this type carries only what the z64
/// body adds. Both fields `None` is the state the presence-only UNIT ext
/// encodes; either field `Some` is what forces the z64 form.
#[cfg(feature = "session-extqos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QosLinkState {
    /// The inclusive priority band this link serves (zenoh endpoint metadata
    /// `prio=start-end`). `None` = no band declared: the peer accepts whatever
    /// band the other side declares.
    pub priorities: Option<crate::session_actions::LinkPriorityRange>,
    /// The reliability class this link serves (zenoh endpoint metadata
    /// `rel=0|1`). `None` = undeclared.
    pub reliability: Option<crate::reliability::Reliability>,
}

/// R2777 — the two directions between this band and the accept state the
/// cookie carries. They live HERE, beside the gated type, so that the
/// accept-state module stays ungated: it names the band with the ungated
/// `Priority` pair, and only this side knows it is a `LinkPriorityRange`.
#[cfg(feature = "session-extqos")]
impl QosLinkState {
    /// This band as the QoS arm of the accept state — the state of a session
    /// that negotiated QoS with this band and class.
    pub fn qos_accept_state(&self) -> crate::accept_state::QosAcceptState {
        crate::accept_state::QosAcceptState::Qos {
            priorities: self.priorities.map(|r| (r.start(), r.end())),
            reliability: self.reliability,
        }
    }

    /// The band an accept state carries. `NoQos` carries NONE, which is
    /// upstream's own reading: its `State::NoQoS` has no band at all, so a
    /// session that did not negotiate QoS reports no metadata rather than the
    /// band it offered.
    pub fn from_qos_accept_state(state: crate::accept_state::QosAcceptState) -> Self {
        match state {
            crate::accept_state::QosAcceptState::NoQos => Self::default(),
            crate::accept_state::QosAcceptState::Qos {
                priorities,
                reliability,
            } => Self {
                priorities: priorities
                    .map(|(a, b)| crate::session_actions::LinkPriorityRange::new(a, b)),
                reliability,
            },
        }
    }
}

/// What an inbound Init ext chain says about the peer's QoS establishment state
/// — the wz mirror of zenoh's `State` enum, returned by
/// [`peer_qos_ext_state`].
#[cfg(feature = "session-extqos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerQos {
    /// Neither `QoS` nor `QoSLink` is present — zenoh `State::NoQoS`.
    NoQoS,
    /// One of the two forms is present; the metadata is the z64 body's (both
    /// `None` for the unit form).
    QoS(QosLinkState),
}

#[cfg(feature = "session-extqos")]
impl PeerQos {
    /// The peer's state as `crate::extqos_offer` read it, projected onto the
    /// link types: the band becomes a `LinkPriorityRange`, which orders its
    /// bounds.
    fn from_state(state: crate::accept_state::QosAcceptState) -> Self {
        match state {
            crate::accept_state::QosAcceptState::NoQos => PeerQos::NoQoS,
            qos => PeerQos::QoS(QosLinkState::from_qos_accept_state(qos)),
        }
    }
}

/// Why a `QoSLink` negotiation was refused. Each variant is one of zenoh's own
/// `zerror!` bail-outs in `establishment/ext/qos.rs`; every one of them aborts
/// the handshake upstream, so wz tears the session down rather than silently
/// degrading to a band neither side agreed to.
#[cfg(feature = "session-extqos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QosLinkError {
    /// Both `QoS` (unit) and `QoSLink` (z64) present on one chain — zenoh
    /// "Extensions QoS and QoSOptimized cannot both be enabled at once".
    BothForms,
    /// The z64 body is not a valid `State` encoding: a reserved tag, or a
    /// priority byte outside `0..=7` (zenoh `Priority::try_from` error /
    /// `zerror!("invalid QoS")`).
    InvalidValue,
    /// Acceptor side: the initiator's `PriorityRange` is not a SUBSET of mine
    /// — zenoh "The PriorityRange received in InitSyn is not a subset of my
    /// PriorityRange".
    PriorityRangeNotSubset,
    /// Initiator side: the acceptor's `PriorityRange` is not a SUPERSET of mine
    /// — zenoh "The PriorityRange received in InitAck is not a superset of my
    /// PriorityRange".
    PriorityRangeNotSuperset,
    /// Both sides declared a reliability and they differ — zenoh "The
    /// Reliability received in Init{Syn,Ack} doesn't match my Reliability".
    ReliabilityMismatch,
    /// R2944 — this link's own endpoint declares a `prio` or `rel` value that
    /// does not parse: upstream's `State::new` reads both with `?`, so the
    /// establishment is refused before a byte is sent.
    InvalidEndpointMetadata,
}

#[cfg(feature = "session-extqos")]
impl From<crate::extqos_offer::QosOfferError> for QosLinkError {
    fn from(refusal: crate::extqos_offer::QosOfferError) -> Self {
        match refusal {
            crate::extqos_offer::QosOfferError::BothForms => QosLinkError::BothForms,
            crate::extqos_offer::QosOfferError::InvalidValue => QosLinkError::InvalidValue,
        }
    }
}

/// R2944 — the link's QoS metadata as its endpoint declares it: the wz mirror
/// of the `is_qos` arm of upstream's `State::new`, which reads the two keys
/// off the endpoint's metadata
/// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs`
/// @ `let metadata = endpoint.metadata();`).
///
/// `prio` follows `PriorityRange::from_str`
/// (`commons/zenoh-protocol/src/core/mod.rs` @ `impl FromStr for PriorityRange {`):
/// `start-end`, or a single `n` meaning `n..=n`, each bound a `u8` in `0..=7`,
/// and nothing after a second `-`. `rel` follows `Reliability::from_str`: a
/// `u8` that is `0` (best effort) or `1` (reliable).
///
/// ONE NAMED DIVERGENCE: a range written backwards (`5-2`) is refused here.
/// Upstream builds it as an empty `RangeInclusive`, a band that covers no
/// priority, and [`LinkPriorityRange`](crate::session_actions::LinkPriorityRange)
/// cannot hold one — its constructor orders its bounds, which would silently
/// turn `5-2` into `2-5`. Refusing is the only answer that does not route
/// traffic on a band the operator did not write.
#[cfg(feature = "session-extqos")]
pub fn qos_link_from_endpoint(
    metadata: &crate::locator::LocatorQosMetadata,
) -> Result<QosLinkState, QosLinkError> {
    qos_link_from_written(
        metadata.priorities.as_deref(),
        metadata.reliability.as_deref(),
    )
}

/// [`qos_link_from_endpoint`] read off an endpoint's `?metadata` span as written, its values
/// borrowed from the span: `None` where the span names neither key, as the locator's metadata is
/// absent then, so a link whose endpoint declares nothing declares nothing. What an engine that
/// keeps each endpoint as its text reads.
#[cfg(feature = "session-extqos")]
pub fn qos_link_from_metadata(metadata: &str) -> Result<Option<QosLinkState>, QosLinkError> {
    use crate::locator::{config_span_value, LOCATOR_PRIORITIES_KEY, LOCATOR_RELIABILITY_KEY};
    let priorities = config_span_value(metadata, LOCATOR_PRIORITIES_KEY);
    let reliability = config_span_value(metadata, LOCATOR_RELIABILITY_KEY);
    if priorities.is_none() && reliability.is_none() {
        return Ok(None);
    }
    qos_link_from_written(priorities, reliability).map(Some)
}

/// The one reading of the two values as written, for [`qos_link_from_endpoint`] and
/// [`qos_link_from_metadata`] alike.
#[cfg(feature = "session-extqos")]
fn qos_link_from_written(
    priorities: Option<&str>,
    reliability: Option<&str>,
) -> Result<QosLinkState, QosLinkError> {
    fn priority(bound: &str) -> Result<crate::qos::Priority, QosLinkError> {
        let byte = bound
            .parse::<u8>()
            .map_err(|_| QosLinkError::InvalidEndpointMetadata)?;
        priority_try_from_wire(byte).ok_or(QosLinkError::InvalidEndpointMetadata)
    }
    let priorities = match priorities {
        None => None,
        Some(written) => {
            let mut bounds = written.split('-');
            let start = priority(bounds.next().unwrap_or(""))?;
            let end = match bounds.next() {
                Some(end) => priority(end)?,
                None => start,
            };
            if bounds.next().is_some() || end.wire_byte() < start.wire_byte() {
                return Err(QosLinkError::InvalidEndpointMetadata);
            }
            Some(crate::session_actions::LinkPriorityRange::new(start, end))
        }
    };
    let reliability = match reliability {
        None => None,
        Some(written) => Some(match written.parse::<u8>() {
            Ok(0) => crate::reliability::Reliability::BestEffort,
            Ok(1) => crate::reliability::Reliability::Reliable,
            _ => return Err(QosLinkError::InvalidEndpointMetadata),
        }),
    };
    Ok(QosLinkState {
        priorities,
        reliability,
    })
}

/// Where the band's last priority sits in the `QoSLink` body: the byte after the first's.
#[cfg(feature = "session-extqos")]
const BAND_END_SHIFT: u32 = 11;

/// Where the reliability bit sits in the `QoSLink` body: past the band's two bytes.
#[cfg(feature = "session-extqos")]
const CLASS_SHIFT: u32 = 19;

/// Pack a QoS state into the `QoSLink` z64 body — byte-for-byte zenoh
/// `State::to_u64` (`ext/qos.rs`), whose three low bits discriminate:
/// `0b000` NoQoS · `0b001` QoS with no metadata · bit 1 = a priority range is
/// present (bytes at shifts 3 and 11) · bit 2 = a reliability is present (bit
/// at shift 19).
#[cfg(feature = "session-extqos")]
pub fn qos_state_to_u64(state: &QosLinkState) -> u64 {
    if state.reliability.is_none() && state.priorities.is_none() {
        return 0b001_u64;
    }
    let mut value = 0b000_u64;
    if let Some(priorities) = state.priorities {
        value |= 0b010_u64;
        value |= (priorities.start().wire_byte() as u64) << 3;
        value |= (priorities.end().wire_byte() as u64) << BAND_END_SHIFT;
    }
    if let Some(reliability) = state.reliability {
        value |= 0b100_u64;
        // zenoh `(bool::from(*reliability) as u64) << 19`, and its `From<Reliability>
        // for bool` is `Reliable => true` — the same 0/1 the wz enum's discriminant
        // already is (`BestEffort = 0, Reliable = 1`).
        value |= (reliability as u8 as u64) << CLASS_SHIFT;
    }
    value
}

/// Unpack a `QoSLink` z64 body — the inverse of [`qos_state_to_u64`] and a
/// mirror of zenoh `State::try_from_u64`, INCLUDING its reject arm (a value
/// whose tag bits are neither `0b000`, `0b001`, nor tag-carrying is an error,
/// not a tolerated unknown).
///
/// The tag rule is written once, in `crate::extqos_offer`, which the observer's
/// fold reads through as well; this projects its answer onto the link types.
#[cfg(feature = "session-extqos")]
pub fn qos_state_try_from_u64(value: u64) -> Result<PeerQos, QosLinkError> {
    Ok(PeerQos::from_state(
        crate::extqos_offer::state_from_link_body(value)?,
    ))
}

/// Build the `QoSLink` ext entry (`zextz64!(0x1)`, header `0x21`) carrying
/// `value` — zenoh `init::ext::QoSLink::new(state.to_u64())`.
#[cfg(feature = "session-extqos")]
pub fn encode_qos_link_ext(value: u64) -> ExtEntryOwned {
    use crate::transport_profile::ExtEntryOwnedVariant;
    use wz_codecs::ext_zint::ExtZint;
    ExtEntryOwned {
        header: QOS_LINK_EXT_HEADER,
        body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value }),
    }
}

/// The single "which QoS ext does this session emit?" seam — zenoh
/// `State::to_exts`, which returns `(Some(QoS), None)` for bare QoS and
/// `(None, Some(QoSLink))` the moment EITHER metadata field is set, never both.
/// Keeping the choice in one function is what makes the exclusivity structural
/// rather than a rule two call sites have to remember.
#[cfg(feature = "session-extqos")]
pub fn encode_qos_ext_for(state: &QosLinkState) -> ExtEntryOwned {
    if state.priorities.is_none() && state.reliability.is_none() {
        encode_qos_ext()
    } else {
        encode_qos_link_ext(qos_state_to_u64(state))
    }
}

/// Project an inbound Init ext chain into the peer's QoS establishment state —
/// zenoh `State::try_from_exts`. Both forms present is the one hard error;
/// neither present is `NoQoS`, and so is a `QoSLink` of body `0`.
#[cfg(feature = "session-extqos")]
pub fn peer_qos_ext_state<E: crate::ext_view::ExtEntryView>(
    extensions: impl IntoIterator<Item = E>,
) -> Result<PeerQos, QosLinkError> {
    Ok(PeerQos::from_state(crate::extqos_offer::state_from_exts(
        extensions,
    )?))
}

/// The shared half of both merges: reliability must MATCH when both sides
/// declare one, and an undeclared side inherits the other's.
#[cfg(feature = "session-extqos")]
fn merge_reliability(
    mine: Option<crate::reliability::Reliability>,
    theirs: Option<crate::reliability::Reliability>,
) -> Result<Option<crate::reliability::Reliability>, QosLinkError> {
    match (mine, theirs) {
        (None, r) | (r, None) => Ok(r),
        (Some(a), Some(b)) if a == b => Ok(Some(a)),
        _ => Err(QosLinkError::ReliabilityMismatch),
    }
}

/// ACCEPTOR merge (zenoh `AcceptFsm::recv_init_syn`): the initiator's band must
/// be a SUBSET of mine, and the negotiated band is the initiator's (the
/// narrower one). An undeclared side inherits the other's band.
#[cfg(feature = "session-extqos")]
pub fn merge_qos_link_init_syn(
    mine: &QosLinkState,
    theirs: &QosLinkState,
) -> Result<QosLinkState, QosLinkError> {
    let priorities = match (mine.priorities, theirs.priorities) {
        (None, p) | (p, None) => p,
        (Some(mine), Some(theirs)) => {
            if mine.includes(&theirs) {
                Some(theirs)
            } else {
                return Err(QosLinkError::PriorityRangeNotSubset);
            }
        }
    };
    Ok(QosLinkState {
        priorities,
        reliability: merge_reliability(mine.reliability, theirs.reliability)?,
    })
}

/// INITIATOR merge (zenoh `OpenFsm::recv_init_ack`): the acceptor's band must
/// be a SUPERSET of mine, and the negotiated band stays MINE. The direction is
/// the mirror image of [`merge_qos_link_init_syn`] — the narrower side always
/// wins, it is just a different side each time.
#[cfg(feature = "session-extqos")]
pub fn merge_qos_link_init_ack(
    mine: &QosLinkState,
    theirs: &QosLinkState,
) -> Result<QosLinkState, QosLinkError> {
    let priorities = match (mine.priorities, theirs.priorities) {
        (None, p) | (p, None) => p,
        (Some(mine_range), Some(theirs_range)) => {
            if theirs_range.includes(&mine_range) {
                Some(mine_range)
            } else {
                return Err(QosLinkError::PriorityRangeNotSuperset);
            }
        }
    };
    Ok(QosLinkState {
        priorities,
        reliability: merge_reliability(mine.reliability, theirs.reliability)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport_profile::{ExtEntryOwned, ExtEntryOwnedVariant};
    use crate::unit_ext::encode_unit_ext;
    use wz_codecs::ext_zint::ExtZint;

    /// Locks the on-the-wire header byte (`0x01` = UNIT encoding | id 0x01, no
    /// M, Z patched by the chain codec) — the shape zenoh emits for the
    /// presence-only `init::ext::QoS`.
    #[test]
    fn qos_ext_header_is_unit_id_one() {
        let ext = encode_qos_ext();
        assert_eq!(ext.header, 0x01, "UNIT enc (0x00) | QOS_EXT_ID (0x01)");
        assert_eq!(ext.ext_id(), QOS_EXT_ID);
    }

    /// The encoded entry is exactly ONE byte (the header) — the presence-only
    /// unit ext carries no body, the defining property of `zextunit!`.
    #[test]
    fn qos_ext_encodes_to_a_single_byte() {
        assert_eq!(encode_qos_ext().as_borrowed().encode_to_vec().len(), 1);
    }

    /// A chain carrying the unit QoS ext projects to `true`.
    #[test]
    fn peer_offer_detected_for_the_unit_form() {
        assert!(peer_offered_qos(&[encode_qos_ext()]));
    }

    /// RANK-2 faithfulness: a priority-configured zenohd sends `QoSLink` (a z64
    /// at id 0x1, header `0x21` = id 0x1 | ENC_Z64 0x20), NOT the unit.
    /// `peer_offered_qos` must STILL read it as QoS (else wz mis-negotiates
    /// NoQoS against a QoS peer). The body here is a band (RealTime..=DataHigh,
    /// `0b010 | (1 << 3) | (4 << 11)`), what upstream writes for an endpoint with
    /// `prio=1-4`; what a body of `0` means is the next test's.
    #[test]
    fn peer_offer_detected_for_the_z64_qoslink_form() {
        let qos_link = ExtEntryOwned {
            header: 0x21, // id 0x1 | ENC_Z64 (0x20)
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint {
                value: 0b010 | (1 << 3) | (4 << 11),
            }),
        };
        assert_eq!(qos_link.ext_id(), QOS_EXT_ID, "the low nibble is the id");
        assert!(
            peer_offered_qos(&[qos_link]),
            "QoSLink (z64) at id 0x1 is is_qos=true, same as the unit form"
        );
    }

    /// A `QoSLink` OF BODY `0` IS NOT AN OFFER, though its header is the z64
    /// one: upstream's `try_from_u64` reads `0` as `NoQoS`. This test used to
    /// pin the opposite (it built the entry from `ExtZint::default()` and
    /// asserted `true`), which made a participant keep `is_qos` on against a
    /// peer upstream would have read as having none.
    #[test]
    fn peer_offer_absent_for_a_qoslink_of_body_zero() {
        let qos_link = ExtEntryOwned {
            header: 0x21,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint::default()),
        };
        assert!(!peer_offered_qos(&[qos_link]));
    }

    /// An empty chain, or one carrying only a FOREIGN establishment ext (a 0x05
    /// LowLatency-shaped unit entry), projects to `false` — QoS is not confused
    /// with a neighbour in the id space.
    #[test]
    fn peer_offer_absent_without_the_ext() {
        assert!(!peer_offered_qos::<&ExtEntryOwned>(&[]));
        assert!(!peer_offered_qos(&[encode_unit_ext(0x05)]));
    }

    // -----------------------------------------------------------------------
    // session-extqos (R311y506) — the z64 `QoSLink` body + the containment.
    // -----------------------------------------------------------------------

    #[cfg(feature = "session-extqos")]
    mod qos_link {
        use super::super::*;
        use crate::qos::Priority;
        use crate::reliability::Reliability;
        use crate::session_actions::LinkPriorityRange;

        fn band(a: Priority, b: Priority) -> LinkPriorityRange {
            LinkPriorityRange::new(a, b)
        }

        /// R2944 — an endpoint's `prio` / `rel` read the way upstream's
        /// `State::new` reads them: a range or a single priority, a `0` / `1`
        /// class, and a refusal for anything else — including a backwards
        /// range, the one named divergence (upstream builds an empty band).
        #[test]
        fn an_endpoints_metadata_is_read_the_way_upstream_reads_it() {
            use crate::locator::LocatorQosMetadata;
            let read = |prio: Option<&str>, rel: Option<&str>| {
                qos_link_from_endpoint(&LocatorQosMetadata {
                    priorities: prio.map(alloc::string::String::from),
                    reliability: rel.map(alloc::string::String::from),
                })
            };
            assert_eq!(
                read(Some("1-4"), Some("1")),
                Ok(state(
                    Some(band(Priority::RealTime, Priority::DataHigh)),
                    Some(Reliability::Reliable)
                )),
                "a range and a class"
            );
            assert_eq!(
                read(Some("3"), None),
                Ok(state(
                    Some(band(Priority::InteractiveLow, Priority::InteractiveLow)),
                    None
                )),
                "a single priority is the one-wide band n..=n"
            );
            assert_eq!(
                read(None, Some("0")),
                Ok(state(None, Some(Reliability::BestEffort))),
                "a class alone"
            );
            for (prio, rel) in [
                (Some("5-2"), None),
                (Some("0-8"), None),
                (Some("1-2-3"), None),
                (Some("x"), None),
                (Some(""), None),
                (None, Some("2")),
                (None, Some("yes")),
            ] {
                assert_eq!(
                    read(prio, rel),
                    Err(QosLinkError::InvalidEndpointMetadata),
                    "prio={prio:?} rel={rel:?} is refused"
                );
            }
        }

        /// An endpoint's metadata span read with its values borrowed, as an engine that keeps
        /// the endpoint as its text reads it: the two keys read as the locator's metadata reads
        /// them, a span that names neither key declaring nothing, and a key of no QoS meaning left
        /// to the link's reader. Turned red by a span that names neither key read as a declared
        /// empty state, which would put the `QoSLink` form on a link that declares nothing.
        #[test]
        fn an_endpoints_metadata_span_is_read_as_its_locator_reads_it() {
            assert_eq!(
                qos_link_from_metadata("prio=1-4;rel=1"),
                Ok(Some(state(
                    Some(band(Priority::RealTime, Priority::DataHigh)),
                    Some(Reliability::Reliable)
                )))
            );
            assert_eq!(
                qos_link_from_metadata("multistream=0;prio=7"),
                Ok(Some(state(
                    Some(band(Priority::Background, Priority::Background)),
                    None
                )))
            );
            assert_eq!(qos_link_from_metadata(""), Ok(None));
            assert_eq!(qos_link_from_metadata("multistream=0"), Ok(None));
            for span in ["prio=5-2", "prio=8", "rel=2", "prio=1;rel=x"] {
                assert_eq!(
                    qos_link_from_metadata(span),
                    Err(QosLinkError::InvalidEndpointMetadata),
                    "{span} is refused"
                );
            }
        }

        fn state(
            priorities: Option<LinkPriorityRange>,
            reliability: Option<Reliability>,
        ) -> QosLinkState {
            QosLinkState {
                priorities,
                reliability,
            }
        }

        /// The five `to_u64` states of zenoh's own doc comment, each pinned to
        /// the EXACT u64 upstream produces. These are the wire bytes a real
        /// zenohd parses, so a drift here is a cross-impl defect, not a style
        /// question.
        ///
        /// Hand-computed from `State::to_u64` (`ext/qos.rs`): tag bit 1 = a
        /// priority range at shifts 3 and 11; tag bit 2 = a reliability bit at
        /// shift 19.
        #[test]
        fn to_u64_matches_zenohs_five_states() {
            // 2. QoS on, no metadata -> the bare `0b001` marker.
            assert_eq!(qos_state_to_u64(&state(None, None)), 0b001);

            // 3. priority range only: RealTime(1)..=DataHigh(4)
            //    = 0b010 | (1 << 3) | (4 << 11) = 2 + 8 + 8192 = 8202.
            assert_eq!(
                qos_state_to_u64(&state(
                    Some(band(Priority::RealTime, Priority::DataHigh)),
                    None
                )),
                0b010 | (1 << 3) | (4 << 11)
            );

            // 4. reliability only: Reliable -> bit 1 at shift 19.
            assert_eq!(
                qos_state_to_u64(&state(None, Some(Reliability::Reliable))),
                0b100 | (1 << 19)
            );
            // BestEffort is the ZERO bit — the tag still marks it present, which
            // is the whole reason the tag exists (0 is a value, not an absence).
            assert_eq!(
                qos_state_to_u64(&state(None, Some(Reliability::BestEffort))),
                0b100
            );

            // 5. both. Control is priority 0, so its `(0 << 3)` term is written
            //    out in the comment rather than the expression — clippy rejects
            //    the identity shift, and dropping it silently would hide WHICH
            //    field occupies bits 3..=10.
            assert_eq!(
                qos_state_to_u64(&state(
                    Some(band(Priority::Control, Priority::Background)),
                    Some(Reliability::Reliable)
                )),
                // 0b110 | (Control=0 << 3) | (Background=7 << 11) | (Reliable=1 << 19)
                0b110 | (7 << 11) | (1 << 19)
            );
        }

        /// `try_from_u64` inverts `to_u64` over every representable state — the
        /// round-trip that keeps the two halves from drifting independently.
        #[test]
        fn u64_round_trips_over_every_state() {
            let priorities = [
                None,
                Some(band(Priority::Control, Priority::Background)),
                Some(band(Priority::RealTime, Priority::DataHigh)),
                Some(band(Priority::Data, Priority::Data)),
            ];
            let reliabilities = [
                None,
                Some(Reliability::Reliable),
                Some(Reliability::BestEffort),
            ];
            for p in priorities {
                for r in reliabilities {
                    let s = state(p, r);
                    let encoded = qos_state_to_u64(&s);
                    match qos_state_try_from_u64(encoded) {
                        Ok(PeerQos::QoS(back)) => assert_eq!(back, s, "round trip for {s:?}"),
                        other => panic!("expected QoS for {s:?}, got {other:?}"),
                    }
                }
            }
        }

        /// `0b000` is NoQoS, and a value whose tag bits are neither `0b000`,
        /// `0b001`, nor tag-carrying is an ERROR — zenoh's `_ => Err(zerror!(
        /// "invalid QoS"))` arm. Tolerating it would negotiate a band off a
        /// body wz did not understand.
        #[test]
        fn zero_is_no_qos_and_a_reserved_tag_is_refused() {
            assert_eq!(qos_state_try_from_u64(0), Ok(PeerQos::NoQoS));
            // tag 0b001 with junk in the high bits: not the bare marker, and no
            // tag bit set -> reserved.
            assert_eq!(
                qos_state_try_from_u64(0b1_0000_0001),
                Err(QosLinkError::InvalidValue)
            );
        }

        /// A priority byte above 7 is REFUSED, not clamped. The field is a full
        /// byte on the wire while `Priority` has 8 values, so this is reachable
        /// from a malformed peer; zenoh errors via `Priority::try_from(..)?`.
        /// Clamping (what `Priority::from_wire` does, correctly, on the 3-bit
        /// Frame field) would negotiate a band the peer never offered.
        #[test]
        fn an_out_of_range_priority_byte_is_refused_not_clamped() {
            // tag 0b010 (priority range present) with start = 9.
            let bad = 0b010_u64 | (9_u64 << 3) | (7_u64 << 11);
            assert_eq!(qos_state_try_from_u64(bad), Err(QosLinkError::InvalidValue));
            // and the same for the END byte.
            let bad_end = 0b010_u64 | (1_u64 << 3) | (8_u64 << 11);
            assert_eq!(
                qos_state_try_from_u64(bad_end),
                Err(QosLinkError::InvalidValue)
            );
        }

        /// The emit choice is structural: no metadata -> the UNIT form (header
        /// `0x01`, one byte); any metadata -> the z64 form (header `0x21`).
        /// zenoh `State::to_exts` never returns both.
        #[test]
        fn the_emitted_form_follows_the_metadata() {
            let unit = encode_qos_ext_for(&state(None, None));
            assert_eq!(unit.header, 0x01);
            assert_eq!(unit.as_borrowed().encode_to_vec().len(), 1);

            let link = encode_qos_ext_for(&state(
                Some(band(Priority::RealTime, Priority::DataHigh)),
                None,
            ));
            assert_eq!(link.header, QOS_LINK_EXT_HEADER);
            assert_eq!(link.header, 0x21, "id 0x1 | ENC_Z64 0x20");
            assert!(
                link.as_borrowed().encode_to_vec().len() > 1,
                "z64 has a body"
            );

            // reliability alone is enough to force the z64 form.
            assert_eq!(
                encode_qos_ext_for(&state(None, Some(Reliability::BestEffort))).header,
                QOS_LINK_EXT_HEADER
            );
        }

        /// `peer_qos_ext_state` is zenoh `try_from_exts`: neither form is
        /// NoQoS, the unit form is metadata-less QoS, the z64 form decodes its
        /// body, and BOTH at once is the one hard error.
        #[test]
        fn peer_state_projects_the_three_cases_and_refuses_both() {
            assert_eq!(
                peer_qos_ext_state::<&ExtEntryOwned>(&[]),
                Ok(PeerQos::NoQoS)
            );
            assert_eq!(
                peer_qos_ext_state(&[encode_qos_ext()]),
                Ok(PeerQos::QoS(QosLinkState::default()))
            );

            let s = state(Some(band(Priority::RealTime, Priority::DataHigh)), None);
            assert_eq!(
                peer_qos_ext_state(&[encode_qos_link_ext(qos_state_to_u64(&s))]),
                Ok(PeerQos::QoS(s))
            );

            assert_eq!(
                peer_qos_ext_state(&[encode_qos_ext(), encode_qos_link_ext(0b001)]),
                Err(QosLinkError::BothForms)
            );

            // A body of 0 is upstream's NoQoS, and a reserved tag is refused.
            assert_eq!(
                peer_qos_ext_state(&[encode_qos_link_ext(0)]),
                Ok(PeerQos::NoQoS)
            );
            assert_eq!(
                peer_qos_ext_state(&[encode_qos_link_ext(0b1000)]),
                Err(QosLinkError::InvalidValue)
            );
        }

        /// THE TWO READINGS OF A CHAIN AGREE: whether a chain offers QoS
        /// (`peer_offered_qos`, which the `&=` merge ANDs) is whether its state
        /// is QoS (`peer_qos_ext_state`, which the band merge reads). They were
        /// two copies of the rule and disagreed on a `QoSLink` of body `0`,
        /// where the first kept `is_qos` on and the second reported `NoQoS`.
        #[test]
        fn the_offer_and_the_state_agree_on_every_chain() {
            let band_body = qos_state_to_u64(&state(
                Some(band(Priority::RealTime, Priority::DataHigh)),
                None,
            ));
            let chains: [alloc::vec::Vec<ExtEntryOwned>; 8] = [
                alloc::vec![],
                alloc::vec![encode_qos_ext()],
                alloc::vec![encode_qos_link_ext(band_body)],
                alloc::vec![encode_qos_link_ext(0b001)],
                alloc::vec![encode_qos_link_ext(0)],
                alloc::vec![encode_qos_link_ext(0b1000)],
                alloc::vec![encode_qos_ext(), encode_qos_link_ext(band_body)],
                alloc::vec![encode_unit_ext(0x05)],
            ];
            for chain in &chains {
                assert_eq!(
                    peer_offered_qos(chain),
                    matches!(peer_qos_ext_state(chain), Ok(PeerQos::QoS(_))),
                    "chain {chain:?}"
                );
            }
        }

        /// ACCEPTOR containment (zenoh `recv_init_syn`): the initiator's band
        /// must be a SUBSET of mine, and the NEGOTIATED band is the initiator's.
        /// The refusal arm is the half that makes this a claim about zenoh's
        /// rule rather than a restatement of "it merged".
        #[test]
        fn acceptor_requires_a_subset_and_adopts_it() {
            let mine = state(Some(band(Priority::Control, Priority::Background)), None);
            let theirs = state(Some(band(Priority::RealTime, Priority::DataHigh)), None);
            assert_eq!(
                merge_qos_link_init_syn(&mine, &theirs),
                Ok(theirs),
                "the narrower initiator band wins"
            );

            // Reversed: a WIDER initiator band is refused.
            assert_eq!(
                merge_qos_link_init_syn(&theirs, &mine),
                Err(QosLinkError::PriorityRangeNotSubset)
            );

            // An undeclared side inherits the other's band, in both directions.
            assert_eq!(
                merge_qos_link_init_syn(&state(None, None), &theirs),
                Ok(theirs)
            );
            assert_eq!(
                merge_qos_link_init_syn(&theirs, &state(None, None)),
                Ok(theirs)
            );
        }

        /// INITIATOR containment (zenoh `recv_init_ack`): the mirror image —
        /// the acceptor's band must be a SUPERSET of mine and MINE survives.
        /// Pinned as its own test because a symmetric implementation would pass
        /// the acceptor test above and still be wrong here.
        #[test]
        fn initiator_requires_a_superset_and_keeps_its_own() {
            let mine = state(Some(band(Priority::RealTime, Priority::DataHigh)), None);
            let theirs = state(Some(band(Priority::Control, Priority::Background)), None);
            assert_eq!(
                merge_qos_link_init_ack(&mine, &theirs),
                Ok(mine),
                "my narrower band survives"
            );
            assert_eq!(
                merge_qos_link_init_ack(&theirs, &mine),
                Err(QosLinkError::PriorityRangeNotSuperset)
            );
        }

        /// Reliability negotiates by EQUALITY, not containment, in both
        /// directions: an undeclared side inherits, a disagreement aborts.
        #[test]
        fn reliability_must_match_when_both_declare_one() {
            let rel = state(None, Some(Reliability::Reliable));
            let best = state(None, Some(Reliability::BestEffort));
            let none = state(None, None);

            assert_eq!(merge_qos_link_init_syn(&rel, &rel), Ok(rel));
            assert_eq!(merge_qos_link_init_syn(&none, &best), Ok(best));
            assert_eq!(merge_qos_link_init_ack(&best, &none), Ok(best));
            assert_eq!(
                merge_qos_link_init_syn(&rel, &best),
                Err(QosLinkError::ReliabilityMismatch)
            );
            assert_eq!(
                merge_qos_link_init_ack(&rel, &best),
                Err(QosLinkError::ReliabilityMismatch)
            );
        }
    }
}
