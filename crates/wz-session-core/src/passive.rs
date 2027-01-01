// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y578 (G2) — the PASSIVE session-context tracker: reading a zenoh
//! session you did not take part in.
//!
//! ## What this exists for
//!
//! Every decoder in this crate already takes bytes and nothing else
//! ([`crate::inbound::parse_inbound`],
//! [`crate::network_message::parse_frame_payload`]). What wz did not have is
//! the thing that tells those decoders WHERE a message starts and WHAT
//! contract the bytes were written under, for a session wz is watching rather
//! than holding.
//!
//! A participant never needs it. It knows the negotiated parameters because it
//! negotiated them, and its link layer was configured with the framing before
//! the first byte moved. An observer knows neither, and both are load-bearing:
//!
//! - **Framing is not fixed.** A stream link length-prefixes every frame with
//!   a 2-byte LE `u16` — until the session negotiates `LowLatency` (`0x5` on
//!   BOTH Inits) and reaches Established, after which the prefix is a 4-byte
//!   LE `u32` (`wz-runtime-tokio/src/stream_link.rs:55-62`, zenoh
//!   `unicast/lowlatency/link.rs`). Read the wrong width for one frame and
//!   every subsequent boundary in that direction is wrong.
//! - **The batch body is not always the batch body.** With `Compression`
//!   (`0x6` on both Inits) negotiated, a post-establishment frame body is an
//!   lz4-wrapped batch ([`crate::compression`]).
//! - **Fragment chains carry rules only above a patch level** — the `0x7`
//!   level ([`crate::extpatch`]) decides whether the `First` / `Drop` markers
//!   mean anything ([`crate::extfragment`]).
//!
//! ## The negotiation an observer must reproduce
//!
//! zenoh finalises each capability at the Init exchange with `&=` on each
//! side, so the session's value is the AND of the two offers; the patch level
//! is the `min` of the two announcements. A participant computes its half and
//! trusts the peer to compute the same. An observer sees BOTH halves and must
//! do the whole thing itself — which is why [`PassiveSession`] tracks per
//! DIRECTION and folds, rather than reusing
//! [`crate::session_actions::SessionLinkActions`]'s single-sided state.
//!
//! ## What this module is NOT
//!
//! No I/O. It takes byte slices and returns decoded frames. Capture ingest
//! (pcap / AF_PACKET, TCP flow reassembly, offset mapping) is G1 and belongs
//! above this layer; what this module owns is the part that needs to
//! understand zenoh.

use alloc::vec::Vec;

use crate::chain_loss::ChainLoss;
use crate::ext_header::{establishment_ext_id as est_ext, ext_eid};
use crate::inbound::{parse_inbound_observed, InboundFrame};
#[cfg(feature = "codec-frame")]
use crate::network_message::{
    parse_frame_payload_best_effort, parse_lowlatency_payload_best_effort, BatchParse,
};
use crate::parse_error::InboundParseError;
use crate::peer_init_caps::PeerInitCaps;
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::{
    AbortReason, DisplacedChain, Fragment as ReasmFragment, IngestOutcome, ReassemblyConfig,
    ReassemblyDispatcher, SnRing,
};
use wz_codecs::ext_entry::ExtEntryOwned;

/// The universal stream length-prefix width: 2-byte LE `u16`.
pub const PREFIX_WIDTH_UNIVERSAL: usize = crate::link::STREAM_BATCH_LENGTH_BYTES;

/// The lowlatency stream length-prefix width: 4-byte LE `u32`, in force only
/// once a session that negotiated `LowLatency` reaches Established.
pub const PREFIX_WIDTH_LOWLATENCY: usize = 4;

/// A stream frame's payload may never exceed the `u16` batch ceiling, which is
/// what bounds the 4-byte prefix's untrusted `u32`. The participant-side read
/// applies the same cap (`wz-runtime-tokio/src/lib.rs:1541`, zenoh's
/// "Batch len is invalid" rejection); an observer that skipped it would let a
/// corrupt capture ask for a ~4 GiB buffer.
pub const MAX_FRAME_PAYLOAD: usize = u16::MAX as usize;

/// Nanoseconds in one millisecond: the factor between the observer's clock,
/// which is kept in NANOSECONDS, and the millisecond reading of it that every
/// older field and key goes on speaking.
///
/// A millisecond reading is always the nanosecond one divided by this, rounded
/// DOWN, so the two cannot name different instants. Rounding down is also what
/// the pcap readers already did when the clock was milliseconds only, which is
/// why moving the clock to nanoseconds moved no millisecond value.
pub const NANOS_PER_MILLI: u64 = 1_000_000;

/// Which half of a session a byte stream carries.
///
/// Named for neither a role nor an address, because the tracker needs neither:
/// it folds the two directions symmetrically, and whoever hands it the bytes
/// says which half they are.
///
/// What the capture layer says is an ORDERING OF ENDPOINTS and not a role.
/// `wz-capture` gives `A` to the half that travels from the lesser
/// `(address, port)` endpoint of a connection to the greater one, which is
/// known from the first packet and never depends on who dialled. So `A` is the
/// acceptor's half whenever the acceptor sorts lower (a router on a small port
/// and a client on an ephemeral one, on one host), and the initiator's when it
/// does not. A serial line has no addresses; there the capture layer gives `A`
/// to the initiator's interface where a handshake frame was captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// The half the caller names first: for a captured connection, the one
    /// travelling from its lesser endpoint to its greater. The initiator is the
    /// half that sends the `Init` whose `a` flag is clear, whichever word that is.
    A,
    /// The other half.
    B,
}

/// The side of a two-direction pair that `seat` names: 0 is [`Direction::A`]'s and any other
/// [`Direction::B`]'s, as `usize::from(direction == Direction::B)` numbers them.
fn side<T>(pair: &[T; 2], seat: usize) -> &T {
    let [a, b] = pair;
    if seat == 0 {
        a
    } else {
        b
    }
}

/// [`side`], to write.
fn side_mut<T>(pair: &mut [T; 2], seat: usize) -> &mut T {
    let [a, b] = pair;
    if seat == 0 {
        a
    } else {
        b
    }
}

impl Direction {
    /// The opposite half.
    pub fn peer(self) -> Self {
        match self {
            Direction::A => Direction::B,
            Direction::B => Direction::A,
        }
    }
}

/// How far the observed session has progressed.
///
/// Deliberately NOT the session FSM ([`crate::session_fsm_unicast`]). That
/// machine models a session wz OWNS — it has roles, timers, and terminal
/// states an observer cannot drive. This is the observer's much smaller
/// question: which of the framing / decoding contracts is in force right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionPhase {
    /// No Init seen yet in either direction. Universal framing.
    #[default]
    Unseen,
    /// One direction's Init has been seen; the capabilities are half-folded
    /// and NOT yet final.
    HalfInit,
    /// Both Inits seen: every capability is negotiated. Framing is still
    /// universal — lowlatency reframes at Established, not at Init.
    InitComplete,
    /// An Open has been seen after the Init exchange. From here the
    /// negotiated framing and body wrapping are in force.
    Established,
    /// A Close was seen. Later bytes on this session are not decodable as
    /// part of it.
    ///
    /// Where the session IS, and nothing about what was SEEN of its
    /// handshake: a `Close` moves the phase here from any other, including
    /// `Unseen`, so a flow that begins at its `Close` is `Closed` and was
    /// never negotiated. [`FlowContext::negotiated`] is the question this
    /// variant cannot answer.
    Closed,
}

/// The parameters an observer infers from watching a handshake — the shape a
/// participant would have been configured with.
///
/// # What is known, and from when
///
/// Every cell is a fact the observer READ or a conclusion drawn from facts it
/// read, and before the message that settles it was seen it is unknown: `None`,
/// never the starting value of the fold that will later produce it. A flow that
/// begins after its handshake, at a `Close` or at any later message, has
/// therefore negotiated nothing, whatever [`Self::phase`] has moved to.
///
/// | cell | known once | value |
/// |---|---|---|
/// | [`Self::negotiated()`] | both Inits are seen | stays set; a `Close` does not clear it |
/// | [`Self::lowlatency()`], [`Self::compression()`], [`Self::qos()`] | both Inits are seen | the `&=` of the two offers |
/// | [`Self::caps`], so [`Self::sn_mask()`] and [`Self::batch_size()`] | the InitAck is seen | the acceptor's answer, its batch at most the InitSyn's where that was seen |
/// | [`Self::joined_caps`], so [`Self::sn_mask_of()`] and, where the senders agree, [`Self::sn_mask()`] | a direction's JOIN is seen, on a link with no handshake | what that sender's latest JOIN states |
/// | [`Self::patch`] | any Init is seen | the `min` of the announcements seen; the session's once negotiated |
/// | [`Self::version`] | any Init is seen | the InitAck's, else the InitSyn's |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowContext {
    /// How far the session has progressed.
    ///
    /// Where the session IS, not what the observer SAW: a flow whose first
    /// message is a `Close` is `Closed` with no Init behind it. A negotiation
    /// is read off [`Self::negotiated`], never off this field.
    pub phase: SessionPhase,
    /// Which directions have carried their own Init, indexed the way
    /// [`Self::open_seen`] is (`A` = 0, `B` = 1). The first Init of a direction
    /// wins: a retransmission is not folded twice.
    ///
    /// The fact [`Self::negotiated`] is read off, and it lives on the CONTEXT
    /// for the reason `open_seen` does. It used to be a private guard on the
    /// session while `negotiated` was read off the PHASE, which cannot carry
    /// it: a `Close` overwrites the phase from any state, so a session that
    /// closed after a full handshake and one that closed having shown nothing
    /// were the same value, and both answered `true`.
    pub init_seen: [bool; 2],
    /// `LowLatency` (`0x5`) offered by BOTH sides, as the running `&=` of the
    /// Inits folded so far. Read through [`Self::lowlatency()`], which is
    /// `None` until the fold is complete: the identity element of an `&=` is
    /// `true`, and a reader that took it for an answer reported a capability
    /// nobody agreed to.
    ///
    /// Once a direction has carried its own `Open`, THAT direction's stream
    /// prefix is 4 bytes — see [`Self::open_seen`] for why the answer is not
    /// session-wide.
    lowlatency: bool,
    /// Which directions have carried their own `Open`, indexed the way
    /// [`Self::init_seen`] is (`A` = 0, `B` = 1).
    ///
    /// R2789 (open debt 812) — the reframing is PER DIRECTION and this is the
    /// field that makes it askable. Each side switches what it SENDS once it
    /// has sent its own `Open`, so between `OpenSyn` and `OpenAck` the two
    /// directions are on DIFFERENT widths. Taking the width from
    /// [`Self::phase`] alone made the first `Open` widen both, and the peer's
    /// still-narrow `OpenAck` was then read as a 4-byte length: a consumer
    /// reported a 15-payload lean capture whose field document held 3, and the
    /// witness reproduces it as `OversizeLength { claimed_len: 2418147332 }`.
    ///
    /// It lives on the CONTEXT rather than on the session because it is not
    /// only a fold guard: it is state a reader of a frame needs in order to ask
    /// the width question at all.
    pub open_seen: [bool; 2],
    /// `Compression` (`0x6`) offered by BOTH sides, as the running `&=`; read
    /// through [`Self::compression()`]. Once established, frame bodies are
    /// lz4-wrapped batches.
    compression: bool,
    /// Per direction, indexed as [`Self::open_seen`] is, whether this observer
    /// INFERRED from the bytes that the direction's batches open with a
    /// `BatchHeader`, because it did not see the Init pair that would say so.
    /// See [`Self::batch_header_active`] and [`BatchHeader::Inferred`].
    batch_header_inferred: [bool; 2],
    /// `QoS` (`0x1`) offered by BOTH sides, as the running `&=`; read through
    /// [`Self::qos()`]. Whether a non-DEFAULT `ext_qos` priority on a Frame or
    /// Fragment is meaningful.
    ///
    /// An Init offers QoS in either of upstream's two forms, the unit `QoS` or
    /// the z64 `QoSLink`, and a `QoSLink` offers it by its BODY: a body of `0` is
    /// upstream's `NoQoS` ([`crate::extqos_offer`] holds the whole rule).
    qos: bool,
    /// The `min` of both sides' `0x7` announcements, `None` until at least one
    /// Init has been seen. `Some(0)` and `None` are DIFFERENT: the first says
    /// a peer announced no patch extension, the second that no Init was
    /// observed at all — a distinction that matters to a reader which attached
    /// mid-session.
    ///
    /// With ONE Init seen this is that Init's announcement, which is an offer
    /// and not yet the session's level: the InitAck carries
    /// `min(acceptor, initiator)` and the initiator adopts it
    /// (`io/zenoh-transport/src/unicast/establishment/ext/patch.rs` @ `Ok(min(PatchType::CURRENT, state.patch))`
    /// and `state.patch = other_ext;`). With both seen the `min` of the two
    /// equals the ack's, so this is the session's level from
    /// [`Self::negotiated`] on.
    pub patch: Option<u8>,
    /// Whether an `Auth` (`0x3`) extension rode either Init. An observer that
    /// sees one knows a decode failure downstream may be authentication, not
    /// corruption.
    pub auth_offered: bool,
    /// Whether a `Shm` (`0x2`) extension rode either Init — a payload may
    /// carry a descriptor into a segment the observer cannot map.
    pub shm_offered: bool,
    /// Which of the four handshake messages carried a `Shm` extension, and how
    /// each Open's was encoded: see [`ShmHandshake`].
    pub shm: ShmHandshake,
    /// Whether a `MultiLink` (`0x4`) extension rode either Init: this session
    /// may span more flows than the one being read.
    pub multilink_offered: bool,
    /// R311y583 (A5) — the session's effective size parameters, `None` until
    /// an InitAck has been observed.
    ///
    /// The resolutions are the ACK's as it states them: both originals refuse an
    /// InitAck that enlarges one
    /// (`peer_init_caps::init_ack_exceeds_advertisement`). The batch is the smaller
    /// of the two Inits', as zenoh takes it: an acceptor may state a larger one than
    /// it was offered, or none, which reads as 65535.
    ///
    /// Decoded through [`PeerInitCaps::from_init_body`] rather than by
    /// re-splitting the packed `sn_res` byte here: that byte is
    /// `(seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)` and the S-clear
    /// defaults are non-obvious, so a second decoder would be a second place
    /// to get it wrong.
    pub caps: Option<PeerInitCaps>,
    /// The smallest batch an Init of the session states, `None` until one is seen.
    init_batch: Option<u16>,
    /// Per direction, indexed as [`Self::open_seen`] is, the size parameters the
    /// direction's latest JOIN states, `None` until it has carried one.
    ///
    /// The [`Self::caps`] of a link with no handshake. A multicast group has no
    /// InitAck to say what ring its SNs run on, and every sender says it instead,
    /// in the JOIN it sends before its first frame and periodically after
    /// (`io/zenoh-transport/src/multicast/link.rs` @ `let message: TransportMessage = Join {`).
    /// A receiver reads a sender's frames on the ring that sender's JOIN states
    /// (`io/zenoh-transport/src/multicast/transport.rs` @ `join.resolution.get(Field::FrameSN),`),
    /// so the two directions are kept apart: one flow can hold two senders, on a
    /// raweth link whose mapping addresses each node to the other.
    ///
    /// A JOIN with its S flag clear states the defaults
    /// ([`PeerInitCaps::from_join_body`]); that is a reading of the message, not
    /// a guess. Never set on a link with a handshake, where a JOIN is not
    /// admissible and is not folded ([`PassiveFrame::inadmissible_on_link`]),
    /// and [`Self::caps`] is never set on a link without one, so at most one of
    /// the two speaks for a flow.
    pub joined_caps: [Option<PeerInitCaps>; 2],
    /// The protocol version the handshake announced, `None` until an Init has
    /// been observed. `Some(0)` and `None` are different, as for [`Self::patch`]:
    /// the first says a peer announced version zero, the second that no Init was
    /// seen.
    ///
    /// # Which Init speaks for the flow
    ///
    /// The InitAck's, when one was observed, and otherwise the InitSyn's. The
    /// two agree on every session that comes up, because the acceptor refuses an
    /// InitSyn whose version is not its own and answers with its own:
    ///
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `if init_syn.version != input.mine_version {`
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `version: input.mine_version,`
    ///
    /// So the choice only decides what a capture of a REFUSED session, or one
    /// joined mid-handshake, reports. It takes the acceptor's word when it has
    /// one, for the reason [`Self::caps`] does, and falls back to the claim the
    /// refusal was about rather than to nothing.
    ///
    /// # Only a version this reader reads is folded
    ///
    /// An Init announcing a version other than
    /// [`wz_codecs::wire_const::PROTOCOL_VERSION`] is not decoded past that byte
    /// ([`InboundParseError::ForeignVersion`]), so it reaches no fold, and this is
    /// `None` or that version. The claim a refused foreign-version InitSyn made is
    /// on its own record, as the error's `version`, which is where a reader
    /// asking why a session was refused finds it.
    pub version: Option<u8>,
}

/// What a flow's VERSION-BEARING messages say about whether its bytes are zenoh.
///
/// # Why the version byte, and why the whole unit
///
/// Arbitrary bytes decode as zenoh transport messages: a few bytes make a
/// KeepAlive or a Frame, and a datagram on any port is read as a batch of them.
/// Nothing in those messages is fixed by the protocol, so none of them is
/// evidence. Four messages are: an Init, a Join, a Scout and a Hello each carry
/// the protocol version, which upstream holds to one value
/// ([`wz_codecs::wire_const::PROTOCOL_VERSION`]).
///
/// The byte alone is one chance in 256, and a capture of an ordinary network
/// reaches it: measured on 300 random datagrams, one began as a Join of version
/// 0x09. So a message of this reader's version counts only when the framing
/// unit that carried it was read WHOLE: every message of the unit decoded and
/// every byte of it was accounted for. Random bytes that happen to open with a
/// well-formed Join do not also happen to end where a batch ends.
///
/// A message announcing another version counts wherever it stands. It is either
/// not zenoh or a zenoh this reader does not implement, and neither is a flow
/// this reader can read as zenoh.
///
/// A flow the capture joined after its handshake carries none of the four until
/// a peer scouts or rejoins, and reads exactly as arbitrary bytes do; this type
/// does not pretend otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VersionEvidence {
    /// Messages of [`wz_codecs::wire_const::PROTOCOL_VERSION`], each in a unit
    /// read whole.
    pub own_version: u64,
    /// Messages refused as [`InboundParseError::ForeignVersion`].
    pub foreign_version: u64,
}

impl VersionEvidence {
    /// One message's contribution, from what its decode came to and whether the
    /// unit that carried it was read whole.
    pub fn observe(&mut self, decode: Result<Option<u8>, &InboundParseError>, whole: bool) {
        match decode {
            Ok(Some(version)) if version == wz_codecs::wire_const::PROTOCOL_VERSION => {
                if whole {
                    self.own_version = self.own_version.saturating_add(1);
                }
            }
            Ok(Some(_)) | Err(InboundParseError::ForeignVersion { .. }) => {
                self.foreign_version = self.foreign_version.saturating_add(1);
            }
            Ok(None) | Err(_) => {}
        }
    }

    /// Two bodies of evidence together, for a flow read by several sessions or a
    /// row that groups several flows.
    pub fn and(self, other: VersionEvidence) -> VersionEvidence {
        VersionEvidence {
            own_version: self.own_version.saturating_add(other.own_version),
            foreign_version: self.foreign_version.saturating_add(other.foreign_version),
        }
    }
}

/// How ONE framing unit read: the closed set [`ReadingEvidence`] counts in.
///
/// A unit is a datagram, or a stream's length-prefixed unit. The three answers
/// PARTITION the units a flow produced, so a unit is counted in exactly one:
///
/// * `Explained` -- every message of the unit decoded and every byte of it is
///   accounted for by a message ([`PassiveFrame::unit_read_whole`], the rule
///   [`VersionEvidence`] reads a version under);
/// * `Residual` -- the unit opens with a message this reader decoded and knows,
///   and the walk stopped before the unit's end: a message it cannot measure
///   followed (an unknown MID, or a decode that failed past the front), so bytes
///   remain that no message accounts for;
/// * `Undecoded` -- the unit's front did not decode, or is a MID this reader
///   cannot name: nothing in it is explained.
///
/// Nothing here says whether the bytes are zenoh. A one-byte datagram is a
/// KeepAlive and so `Explained`; a compressed zenoh session whose batches this
/// reader cannot decompress is `Undecoded`. The word is what the READER made of
/// the unit, which is a fact about the reading, and a consumer that wants a
/// verdict has [`VersionEvidence`] for that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitReading {
    /// Every message decoded and every byte accounted for.
    Explained,
    /// A known message at the front, and bytes left that no message accounts for.
    Residual,
    /// The front did not decode, or is a message this reader cannot name.
    Undecoded,
}

impl UnitReading {
    /// How the unit these `frames` came out of read.
    ///
    /// `frames` are the records of ONE unit, in order, as
    /// [`ReadUnit::frames`] holds them: the walk stamps
    /// [`PassiveFrame::unit_read_whole`] on every one of them, and the front
    /// record says what the unit opened with. An empty slice is not a unit and
    /// answers `None`.
    pub fn of_frames(frames: &[PassiveFrame]) -> Option<UnitReading> {
        let front = frames.first()?;
        Some(if front.unit_read_whole {
            UnitReading::Explained
        } else {
            match &front.frame {
                Ok(InboundFrame::Unknown { .. }) | Err(_) => UnitReading::Undecoded,
                Ok(_) => UnitReading::Residual,
            }
        })
    }

    /// How a scouting datagram read: the one message it carries decoded, and
    /// took the whole datagram or did not (`whole`). A scouting datagram is
    /// a unit of one message, which is why this takes no frame list.
    pub fn of_scouting<T>(decode: &Result<T, InboundParseError>, whole: bool) -> UnitReading {
        match (decode, whole) {
            (Ok(_), true) => UnitReading::Explained,
            (Ok(_), false) => UnitReading::Residual,
            (Err(_), _) => UnitReading::Undecoded,
        }
    }
}

/// Units of one [`UnitReading`], and the bytes they carried.
///
/// Both, because a count alone is a weak witness: a flow of a hundred one-byte
/// units and a flow of a hundred full batches explain the same number of units
/// and very different numbers of bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnitTally {
    /// Framing units.
    pub units: u64,
    /// Their bytes, as the walk read them: [`PassiveFrame::unit_len`], which for
    /// an lz4 batch is the length of the decompressed bytes and for a stream
    /// unit does not include the length prefix.
    pub bytes: u64,
}

impl UnitTally {
    fn add(&mut self, bytes: usize) {
        self.units = self.units.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes as u64);
    }

    fn and(self, other: UnitTally) -> UnitTally {
        UnitTally {
            units: self.units.saturating_add(other.units),
            bytes: self.bytes.saturating_add(other.bytes),
        }
    }
}

/// How a flow's framing units READ: the evidence beside [`VersionEvidence`].
///
/// # What it is for
///
/// [`VersionEvidence`] decides whether a flow is zenoh from four messages that
/// carry a version, and a capture that joined a session after its handshake has
/// none of them: it reads `unproven`, exactly as arbitrary bytes do. The two
/// are the same observation to the VERDICT, and they are not the same
/// observation to the READING: a session joined mid-stream reads, unit after
/// unit, as messages that account for every byte, while arbitrary bytes mostly
/// do not. This type keeps the count that tells the two apart, and it is
/// evidence and not a verdict: one `Explained` unit is a KeepAlive, which a
/// byte of `0x04` is.
///
/// # What it counts, and what it does not
///
/// Framing units, each in exactly one of [`UnitReading`]'s three classes, at
/// ingest, so a retention ceiling that discarded the messages does not move it.
/// A stream whose framing this reader lost counts no unit for the bytes it
/// skipped while resynchronising: those are not units, and the flow's resync
/// record says them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadingEvidence {
    /// Units every byte of which a decoded message accounts for.
    pub explained: UnitTally,
    /// Units that opened with a known message and left bytes unaccounted for.
    pub residual: UnitTally,
    /// Units whose front did not decode or is not a message this reader names.
    pub undecoded: UnitTally,
}

impl ReadingEvidence {
    /// One unit's contribution: how it read and how many bytes it was.
    pub fn observe(&mut self, reading: UnitReading, bytes: usize) {
        match reading {
            UnitReading::Explained => self.explained.add(bytes),
            UnitReading::Residual => self.residual.add(bytes),
            UnitReading::Undecoded => self.undecoded.add(bytes),
        }
    }

    /// The unit these `frames` came out of, counted. Nothing for an empty slice.
    pub fn observe_frames(&mut self, frames: &[PassiveFrame]) {
        if let (Some(reading), Some(front)) = (UnitReading::of_frames(frames), frames.first()) {
            self.observe(reading, front.unit_len);
        }
    }

    /// Units of every class.
    pub fn units(&self) -> u64 {
        self.explained
            .units
            .saturating_add(self.residual.units)
            .saturating_add(self.undecoded.units)
    }

    /// Two bodies of evidence together, for a row that groups several flows.
    pub fn and(self, other: ReadingEvidence) -> ReadingEvidence {
        ReadingEvidence {
            explained: self.explained.and(other.explained),
            residual: self.residual.and(other.residual),
            undecoded: self.undecoded.and(other.undecoded),
        }
    }
}

/// What the observer knows of ONE direction's half of a session, as of the
/// last byte it read.
///
/// Kept apart from [`FlowContext`] on purpose. The context is copied onto every
/// frame, and these change with every record: a per-frame copy of a last-seen
/// instant would be the same number a thousand times and a different one on
/// the thousand-and-first. They answer a different question too. The context
/// says what the handshake negotiated for the SESSION; this says what each
/// SENDER has done, which is what a reader judging "is this direction still
/// talking, and how did it stop" needs and what no negotiated value can say.
///
/// Every field is a statement of what was OBSERVED, and none is a verdict.
/// Whether a direction has expired is an arithmetic on `lease_ms`,
/// `last_seen_ms` and a clock this type does not have, and it is the reader's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HalfFacts {
    /// The lease this direction's sender announced in its own `Open`, in
    /// milliseconds; `None` until that `Open` was read. A sender's lease says
    /// how long its PEER tolerates silence from it, so it is the figure that
    /// judges THIS direction going quiet.
    pub lease_ms: Option<u64>,
    /// The capture instant of the last message record this direction produced,
    /// in the observer's milliseconds. A record counts whether it decoded or
    /// not, because traffic that cannot be read is still traffic. `None` while
    /// nothing was read with a clock, which is a different fact from `Some(0)`.
    ///
    /// The instant is the record's own: [`PassiveFrame::observed_at_ns`] of that
    /// record, divided down.
    pub last_seen_ms: Option<u64>,
    /// The same instant as [`Self::last_seen_ms`] to the nanosecond: that field
    /// is this one divided by [`NANOS_PER_MILLI`], rounded down, and it is
    /// `None` exactly when this one is.
    pub last_seen_ns: Option<u64>,
    /// Whether this direction carried a `Close`. Whichever scope it asked for:
    /// the frame's own row says which.
    pub close_seen: bool,
    /// The ring origin this direction's sender announced in its own `Open`
    /// (`initial_sn`); `None` until that `Open` was read.
    pub initial_sn: Option<u64>,
    /// Whether that origin is zenoh's derivation over the two zids
    /// ([`crate::initial_sn::zenoh_initial_sn`], the sender's zid first) on
    /// the session's ring. `None` where it cannot be judged: no `Open` from
    /// this direction, either `Init` unseen (no zid), or the ring unknown.
    ///
    /// An observation about the SENDER and not a fault: zenoh derives its
    /// origin, and an implementation that draws it (zenoh-pico) or states a
    /// constant reads `not_derived` while being correct on the wire.
    pub initial_sn_derivation: Option<InitialSnDerivation>,
}

/// Whether a sender's announced `initial_sn` is zenoh's derivation over the
/// session's two zids ([`HalfFacts::initial_sn_derivation`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitialSnDerivation {
    /// The announced origin is the derivation's value.
    Derived,
    /// It is not.
    NotDerived,
}

/// Whether a direction's batches open with a `BatchHeader`, and on what grounds
/// ([`FlowContext::batch_header`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BatchHeader {
    /// No header: compression was not negotiated, or the capture holds no Init
    /// and the bytes showed none.
    #[default]
    Absent,
    /// The Init pair negotiated compression and the direction has sent its
    /// `Open`.
    Negotiated,
    /// The capture holds no Init, and the bytes showed a header: the last unit
    /// of the direction that read whole in only one of the two readings read
    /// whole behind a header byte, or the stream's framing was found again on
    /// a chain of boundaries that open with one. The direction is read headed
    /// until the bytes show otherwise.
    Inferred,
}

/// What one direction's bytes showed about its `BatchHeader` while no Init had
/// been seen ([`PassiveSession::batch_header_evidence`]): the grounds an
/// inferred reading rests on, which a reader of the inference can weigh.
///
/// A unit counts when it reads whole in exactly one of the two readings (as
/// it stands, or behind a header byte); a unit that reads whole in both or in
/// neither decides nothing and is not counted. A resynchronisation counts
/// when the stream's framing was found again on a chain of boundaries all in
/// one reading.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchHeaderEvidence {
    /// Units that read whole behind a header byte and not as they stand.
    pub headed_units: u64,
    /// Units that read whole as they stand and not behind a header byte.
    pub plain_units: u64,
    /// Framings found again on a chain of headed boundaries.
    pub headed_resyncs: u64,
    /// Framings found again on a chain of plain boundaries.
    pub plain_resyncs: u64,
}

impl BatchHeaderEvidence {
    /// Whether anything was counted.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What one direction's units showed of the two limits a session negotiates
/// ([`PassiveSession::batch_size_floor`], [`PassiveSession::sn_mask_floor`]).
///
/// Only a unit that read whole and carries no `Init` or `Open` counts. A unit
/// that did not read whole may be noise, and its length and SNs say nothing
/// about a sender; the handshake messages are sent before the batch size is
/// agreed, so their units are not bound by it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnitExtents {
    /// The longest unit counted, in the bytes the wire carried for it (a
    /// stream unit's length prefix not among them), or 0 where none counted.
    /// The batch is the buffer a sender fills, so no unit is longer than the
    /// batch size the session negotiated.
    pub longest_unit: u64,
    /// The largest sequence number a counted `Frame` or `Fragment` carried. A
    /// sender cannot put on the wire a number its ring does not hold.
    pub largest_sn: Option<u64>,
}

/// A parameter the handshake may state and the bytes bound from below: the
/// reading with its basis, and what the bytes alone say.
///
/// `value` is `Some` exactly when `basis` is [`Basis::Stated`]. `at_least` is
/// the bound the bytes put under the value, written only where it says
/// something: where `basis` is [`Basis::Absent`] (nothing states the value, and
/// the bytes show it is no less than this) or [`Basis::Conflicting`] (the
/// handshake stated `stated` and the bytes show more). Under `Stated` the
/// handshake's value is exact and the bytes agree with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorReading {
    pub value: Option<u64>,
    pub basis: Basis,
    pub at_least: Option<u64>,
    /// What the handshake stated, set only when `basis` is
    /// [`Basis::Conflicting`] (where `value` is `None`: neither reading is
    /// taken).
    pub stated: Option<u64>,
}

impl FloorReading {
    /// What the handshake stated (`None` where the capture holds none) read
    /// against the floor the bytes put under it (`None` where they put none).
    pub fn of(stated: Option<u64>, floor: Option<u64>) -> Self {
        match (stated, floor) {
            (Some(v), Some(f)) if f > v => Self {
                value: None,
                basis: Basis::Conflicting,
                at_least: Some(f),
                stated: Some(v),
            },
            (Some(v), _) => Self {
                value: Some(v),
                basis: Basis::Stated,
                at_least: None,
                stated: None,
            },
            (None, f) => Self {
                value: None,
                basis: Basis::Absent,
                at_least: f,
                stated: None,
            },
        }
    }
}

/// On what grounds a session parameter's value is known
/// ([`FlowContext::compression_reading`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// The handshake the capture holds said it.
    Stated,
    /// The capture holds no handshake, and the bytes showed it. A reading of
    /// the bytes so far, which later bytes can overturn.
    Inferred,
    /// The capture holds no handshake, and the bytes showed two values that
    /// cannot both hold: the session's two directions read differently. There
    /// are grounds, and they disagree, which is not the same as having none.
    Conflicting,
    /// Nothing in the capture says it.
    Absent,
}

/// A session parameter's value and the grounds it is known on: `value` is
/// `Some` exactly when `basis` is [`Basis::Stated`] or [`Basis::Inferred`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading<T> {
    pub value: Option<T>,
    pub basis: Basis,
}

impl<T> Reading<T> {
    /// A value the handshake said, or `Absent` where it said nothing.
    pub fn stated(value: Option<T>) -> Self {
        let basis = if value.is_some() {
            Basis::Stated
        } else {
            Basis::Absent
        };
        Self { value, basis }
    }
}

impl Default for FlowContext {
    fn default() -> Self {
        Self {
            phase: SessionPhase::Unseen,
            // The shape of `open_seen` below, not of the `&=` folds: a direction
            // has carried its Init or it has not.
            init_seen: [false; 2],
            // Every capability starts TRUE and is ANDed down by each Init
            // observed, mirroring zenoh's `state.is_x &= other_ext.is_some()`.
            // The fields are private and `negotiated()` gates every accessor,
            // which is what keeps this identity element from ever being READ as
            // a negotiated `true`.
            lowlatency: true,
            // NOT the `true`-then-AND-down shape above: a direction has
            // carried an Open or it has not, and nothing observed later can
            // make that false.
            open_seen: [false; 2],
            compression: true,
            batch_header_inferred: [false; 2],
            qos: true,
            patch: None,
            auth_offered: false,
            shm_offered: false,
            shm: ShmHandshake::UNSEEN,
            multilink_offered: false,
            caps: None,
            init_batch: None,
            joined_caps: [None; 2],
            version: None,
        }
    }
}

impl FlowContext {
    /// The stream length-prefix width in force RIGHT NOW.
    ///
    /// The reframing is gated on BOTH `lowlatency` being negotiated and the
    /// session having reached Established, because that is exactly when the
    /// participant's link flips its own flag
    /// (`stream_link.rs:55-62`: the lowlatency open helper sets it "at
    /// Established"). A handshake frame on a lowlatency-bound session is still
    /// 2-byte-prefixed, so an observer that flipped at Init would mis-frame
    /// the Open exchange.
    /// The stream prefix width to read `direction` at, right now.
    ///
    /// R2789 (open debt 812) — takes a direction because the answer differs
    /// between them for the whole `OpenSyn`..`OpenAck` window.
    pub fn prefix_width(&self, direction: Direction) -> usize {
        if self.lowlatency_active(direction) {
            PREFIX_WIDTH_LOWLATENCY
        } else {
            PREFIX_WIDTH_UNIVERSAL
        }
    }

    /// Lowlatency is NEGOTIATED and IN FORCE **for `direction`**.
    ///
    /// The first three terms are the session's; the fourth is why this takes
    /// an argument at all ([`Self::open_seen`]). A direction reads lean once
    /// it has carried its OWN `Open`, not once the session has seen one.
    pub fn lowlatency_active(&self, direction: Direction) -> bool {
        self.negotiated()
            && self.lowlatency
            && self.phase == SessionPhase::Established
            && *side(&self.open_seen, usize::from(direction == Direction::B))
    }

    /// Is a message whose first byte is `header`, sent by `direction`, a BARE
    /// NETWORK message: no `Frame` around it, the byte a network header?
    ///
    /// On a lean link every message but `Close` and `KeepAlive` is one, which is
    /// upstream's own dispatch
    /// (`commons/zenoh-codec/src/transport/mod.rs` @ `id::KEEP_ALIVE => TransportBodyLowLatency::KeepAlive(codec.read(&mut *reader)?),`).
    /// It is a method so the fold and the single-message reader
    /// (`dissect::dissect_message`) can be held against ONE statement of the
    /// rule: the second cannot ask about a direction or an `Open`, and a test
    /// pins exactly where the two answers part.
    pub fn reads_bare_network(&self, direction: Direction, header: u8) -> bool {
        self.lowlatency_active(direction)
            && !matches!(
                header & 0x1f,
                wz_codecs::wire_const::T_MID_CLOSE | wz_codecs::wire_const::T_MID_KEEP_ALIVE
            )
    }

    /// Every batch `direction` sends from here on begins with a
    /// one-byte `BatchHeader`, whose bit 0 says whether the rest of the batch
    /// is lz4.
    ///
    /// # Where the header is, measured against upstream
    ///
    /// Compression wraps the BATCH, not a message inside it: the sender
    /// reserves the header byte ahead of the batch's messages and compresses
    /// everything behind it, and the receiver reads the header and
    /// decompresses the whole payload before it decodes one message. A stream
    /// unit is `[length][header][payload]`, the length covering both.
    ///
    /// `io/zenoh-transport/src/common/batch.rs` @ `fn compress(&mut self, support: &mut BBuf)`
    /// `io/zenoh-transport/src/common/batch.rs` @ `let zslice = self.decompress(p, buff)?;`
    ///
    /// # When, and why per direction
    ///
    /// Each side reconfigures its link for compression once IT has sent its
    /// `Open`, and the acceptor sends its `OpenAck` with compression switched
    /// off for that one message. So the two directions start at their own
    /// `Open`, which is [`Self::open_seen`] — the same per-direction switch
    /// lowlatency's width uses, for the same reason.
    ///
    /// `io/zenoh-transport/src/unicast/establishment/open.rs` @ `is_compression: state.link.ext_compression.is_compression(),`
    /// `io/zenoh-transport/src/unicast/link.rs` @ `pub(crate) async fn send_open_ack(mut self)`
    ///
    /// Not on a lowlatency link: that transport writes each message straight
    /// to the link with no batch and no header.
    ///
    /// `io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `pub(crate) async fn send_with_link(`
    ///
    /// # The session-wide answer it replaced
    ///
    /// R2972 removed `compression_active`, a session-wide "negotiated and
    /// established" that the batch header had already stopped the decoder from using.
    /// It answered `true` on a lowlatency link, where no batch carries a
    /// header, and it could not say which direction had switched — the two
    /// questions whose wrong answers were that defect. Its inputs stay on the
    /// field document (`negotiated`, `compression`, `phase`), so no reader lost
    /// a fact; `accessor_reach_census.py` found it asked by no packaged surface.
    ///
    /// # Without the handshake
    ///
    /// A capture that began after the Init pair holds no negotiation, and a
    /// compressed session's every batch still opens with the header. Read as a
    /// message, that byte is an OAM or an Init MID and the unit does not decode,
    /// so the whole session read as bytes that are not zenoh. Where the pair was
    /// not seen, the answer is what the bytes showed: [`BatchHeader::Inferred`].
    pub fn batch_header_active(&self, direction: Direction) -> bool {
        self.batch_header(direction) != BatchHeader::Absent
    }

    /// Whether no Init of either direction was seen: the capture joined the
    /// session after its handshake, and the only place left to learn the
    /// framing from is the bytes. One Init seen is a handshake in progress, and
    /// its partner's arrival settles the framing the way a negotiation does.
    pub fn holds_no_init(&self) -> bool {
        !self.init_seen.iter().any(|seen| *seen)
    }

    /// Whether, and on what grounds, `direction`'s batches open with a
    /// `BatchHeader`. See [`Self::batch_header_active`].
    pub fn batch_header(&self, direction: Direction) -> BatchHeader {
        let seat = usize::from(direction == Direction::B);
        if !self.negotiated() {
            return if self.holds_no_init() && *side(&self.batch_header_inferred, seat) {
                BatchHeader::Inferred
            } else {
                BatchHeader::Absent
            };
        }
        if self.compression
            && !self.lowlatency
            && self.phase == SessionPhase::Established
            && *side(&self.open_seen, seat)
        {
            BatchHeader::Negotiated
        } else {
            BatchHeader::Absent
        }
    }

    /// Whether `direction`'s batches open with a `BatchHeader`, as the last
    /// unit or resynchronisation that decided it showed ([`walk_unit`]'s
    /// probe, [`PassiveSession::read_unit`]'s scan). Ignored once the Init
    /// pair is seen: the negotiation is the answer then.
    fn set_batch_header_inferred(&mut self, direction: Direction, headed: bool) {
        *side_mut(
            &mut self.batch_header_inferred,
            usize::from(direction == Direction::B),
        ) = headed;
    }

    /// Whether the session negotiated compression, and on what grounds, given
    /// what each direction's bytes showed (`evidence`, `a` then `b`; see
    /// [`PassiveSession::compression_reading`]).
    ///
    /// With the Init pair in the capture the negotiation says it
    /// ([`Self::compression()`], [`Basis::Stated`]). With one Init only, the
    /// handshake is in progress and nothing says it yet.
    ///
    /// With no Init the bytes say it. Each direction reads as its last
    /// deciding unit or resynchronisation read: a header means compression
    /// was negotiated, because only a negotiated session puts one on its
    /// batches; a batch that reads whole with no header means it was not,
    /// because a link that does not batch (lowlatency) sends no batch to read
    /// and a batching link of a compressed session heads every batch after its
    /// `Open`. A direction with no evidence says nothing. One reading from the
    /// directions that have evidence is [`Basis::Inferred`]; two is
    /// [`Basis::Conflicting`], with no value.
    pub fn compression_reading(&self, evidence: [BatchHeaderEvidence; 2]) -> Reading<bool> {
        if self.negotiated() {
            return Reading::stated(self.compression());
        }
        if !self.holds_no_init() {
            return Reading::stated(None);
        }
        let mut headed = false;
        let mut plain = false;
        for (seen, inferred) in evidence.iter().zip(self.batch_header_inferred) {
            if !seen.is_empty() {
                if inferred {
                    headed = true;
                } else {
                    plain = true;
                }
            }
        }
        match (headed, plain) {
            (true, true) => Reading {
                value: None,
                basis: Basis::Conflicting,
            },
            (false, false) => Reading::stated(None),
            (headed, _) => Reading {
                value: Some(headed),
                basis: Basis::Inferred,
            },
        }
    }

    /// Whether the observer SAW the handshake that fixes the session's
    /// parameters: an Init in each direction. From then on the capabilities are
    /// a NEGOTIATION rather than a partial fold.
    ///
    /// # Why the Init pair and not the phase
    ///
    /// The Init exchange is what settles every capability. Each side computes
    /// `is_x &= other_ext.is_some()` on the Init it receives and the acceptor
    /// sends the result in its InitAck, and the patch level is the `min` the
    /// InitAck carries:
    ///
    /// `io/zenoh-transport/src/unicast/establishment/ext/lowlatency.rs` @ `state.is_lowlatency &= other_ext.is_some();`
    /// `io/zenoh-transport/src/unicast/establishment/ext/compression.rs` @ `state.is_compression &= other_ext.is_some();`
    /// `io/zenoh-transport/src/unicast/establishment/ext/patch.rs` @ `Ok(min(PatchType::CURRENT, state.patch))`
    ///
    /// The `Open` exchange settles none of them: for lowlatency, compression
    /// and QoS the open messages carry no extension, and there is no patch
    /// extension in Open at all.
    ///
    /// `io/zenoh-transport/src/unicast/establishment/ext/lowlatency.rs` @ `Ok(None)`
    /// `io/zenoh-transport/src/unicast/establishment/ext/compression.rs` @ `Ok(None)`
    /// `io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @ `Ok(None)`
    /// `io/zenoh-transport/src/unicast/establishment/ext/patch.rs` @ `unimplemented!("There is no patch extension in OPEN")`
    ///
    /// So this is `true` after the second Init and `phase` says how far the
    /// session got from there (`InitComplete` when no `Open` was seen).
    ///
    /// # What it is NOT
    ///
    /// It is not read off [`Self::phase`], because the phase is where the
    /// session IS and a `Close` overwrites it from any state: a flow that
    /// begins at its `Close` is `Closed` and negotiated nothing, and a flow
    /// that joined after its handshake is the same whatever it carried next.
    /// Both used to answer `true`, with every capability reading as the
    /// starting `true` of the fold. It is not retracted by a `Close` either:
    /// a session that closed after its Init pair was negotiated.
    ///
    /// Reading a capability before this holds is reading the identity element
    /// of an `&=`, not an answer, so [`Self::lowlatency()`],
    /// [`Self::compression()`] and [`Self::qos()`] say `None` until it does.
    pub fn negotiated(&self) -> bool {
        self.init_seen[0] && self.init_seen[1]
    }

    /// `LowLatency` (`0x5`) negotiated for the session — offered by BOTH sides —
    /// or `None` while the Init pair has not been seen ([`Self::negotiated`]).
    /// Not "in force": that is [`Self::lowlatency_active`], per direction.
    pub fn lowlatency(&self) -> Option<bool> {
        self.negotiated().then_some(self.lowlatency)
    }

    /// `Compression` (`0x6`) negotiated for the session — offered by BOTH
    /// sides — or `None` while the Init pair has not been seen. Whether a
    /// direction's batches carry the header is [`Self::batch_header_active`].
    pub fn compression(&self) -> Option<bool> {
        self.negotiated().then_some(self.compression)
    }

    /// `QoS` (`0x1`) negotiated for the session — offered by BOTH sides, each in
    /// either of upstream's forms (the unit `QoS` or a `QoSLink` whose body is
    /// not `NoQoS`; see [`crate::extqos_offer`]) — or `None` while the Init pair
    /// has not been seen.
    pub fn qos(&self) -> Option<bool> {
        self.negotiated().then_some(self.qos)
    }

    /// zenoh `PatchType::has_fragmentation_markers` over the negotiated level
    /// — whether the Fragment `First` / `Drop` markers may be enforced on this
    /// flow ([`crate::extfragment`]). `false` while no Init has been seen.
    /// R311y583 (A5) — the SN ring mask this session's fragment chains are
    /// compared at, at the width the wire carries ([`crate::sn::wire::mask_from_res`]).
    ///
    /// `None` until an InitAck has been observed, and a caller must NOT
    /// substitute a default: a mask that is too WIDE reads a legitimate
    /// wraparound as a gap, and one too NARROW reads a gap as a wraparound.
    /// Both produce a reassembly verdict that looks decisive and is not, which
    /// is why this returns an absence rather than a guess. The chain router is
    /// told the absence (`reassembly_dispatch::SnRing::Unknown`) and follows a
    /// chain on steps of plain `+1` alone.
    ///
    /// On a link with no handshake it is the ring the senders' JOINs state
    /// ([`Self::joined_caps`]), when every direction that carried one states
    /// the same; `None` when two senders state different rings, whose frames
    /// are judged each on its own ([`Self::sn_mask_of`]).
    pub fn sn_mask(&self) -> Option<u64> {
        self.agreed(|c| c.seq_num_res)
            .map(crate::sn::wire::mask_from_res)
    }

    /// R311y585 (A5) — the batch ceiling the two Inits agreed to, `None` until
    /// an InitAck has been observed. On a link with no handshake it is the
    /// batch size the senders' JOINs state, on the rule [`Self::sn_mask`]
    /// follows.
    pub fn batch_size(&self) -> Option<u16> {
        self.agreed(|c| c.batch_size)
    }

    /// The size parameters `direction`'s frames are read in: the InitAck's on
    /// a link with a handshake, the direction's own JOIN's on one without.
    pub fn caps_of(&self, direction: Direction) -> Option<PeerInitCaps> {
        self.caps.or(*side(
            &self.joined_caps,
            usize::from(direction == Direction::B),
        ))
    }

    /// The SN ring `direction`'s frames are judged on ([`Self::caps_of`]),
    /// with [`Self::sn_mask`]'s rule that an unknown ring is `None`.
    pub fn sn_mask_of(&self, direction: Direction) -> Option<u64> {
        self.caps_of(direction)
            .map(|c| crate::sn::wire::mask_from_res(c.seq_num_res))
    }

    /// The batch ceiling `direction`'s units are held to ([`Self::caps_of`]).
    pub fn batch_size_of(&self, direction: Direction) -> Option<u16> {
        self.caps_of(direction).map(|c| c.batch_size)
    }

    /// One size parameter for the whole flow: the InitAck's, or the one value
    /// every JOIN-stated direction agrees on.
    fn agreed<T: PartialEq>(&self, field: impl Fn(PeerInitCaps) -> T) -> Option<T> {
        if let Some(caps) = self.caps {
            return Some(field(caps));
        }
        match self.joined_caps.map(|c| c.map(&field)) {
            [Some(a), Some(b)] if a != b => None,
            [a, b] => a.or(b),
        }
    }

    pub fn fragmentation_markers(&self) -> bool {
        self.patch
            .is_some_and(crate::extpatch::has_fragmentation_markers)
    }

    /// Record one Init's `version`: the acceptor's always, the initiator's only
    /// while nothing has been recorded. See [`Self::version`] for why.
    fn fold_version(&mut self, is_ack: bool, announced: u8) {
        if is_ack || self.version.is_none() {
            self.version = Some(announced);
        }
    }

    /// Fold ONE side's Init ext chain in. Idempotent per direction is the
    /// CALLER's business — [`PassiveSession`] records which directions have
    /// been folded in [`Self::init_seen`] so a retransmitted Init cannot
    /// double-AND a capability back on.
    fn fold_init(&mut self, extensions: &[ExtEntryOwned]) {
        self.lowlatency &= has_est_ext(extensions, est_ext::LOWLATENCY);
        self.compression &= has_est_ext(extensions, est_ext::COMPRESSION);
        self.qos &= crate::extqos_offer::offers_qos(extensions);
        self.auth_offered |= has_any_ext_id(extensions, est_ext::AUTH);
        self.shm_offered |= has_any_ext_id(extensions, est_ext::SHM);
        self.multilink_offered |= has_any_ext_id(extensions, est_ext::MULTILINK);
        let announced = crate::extpatch::peer_patch(extensions);
        self.patch = Some(match self.patch {
            Some(prev) => crate::extpatch::negotiate_patch(prev, announced),
            None => announced,
        });
    }
}

/// Presence of a UNIT-encoded capability offer at `id`. Matches on the
/// extension IDENTITY (encoding bits included), so a z64 or ZBuf entry
/// sharing the 4-bit id field is not read as the offer — the R311y505 defect,
/// which an observer is MORE exposed to than a participant is, since it reads
/// every peer's chain rather than only the ones wz interoperates with.
fn has_est_ext(extensions: &[ExtEntryOwned], id: u8) -> bool {
    extensions.iter().any(|e| ext_eid(e.header) == id)
}

/// Presence of ANY entry on the 4-bit id field, whatever its encoding. Used
/// for the "was this offered at all" flags, where the observer wants to know
/// that the id was on the wire even in a form it does not decode (zenoh's
/// `Shm` is a ZBuf while wz's offer is a UNIT — both are an SHM offer as far
/// as "can I expect descriptors" is concerned).
fn has_any_ext_id(extensions: &[ExtEntryOwned], id: u8) -> bool {
    extensions
        .iter()
        .any(|e| crate::ext_header::ext_id(e.header) == id)
}

/// How a handshake message's `Shm` (`0x2`) extension was encoded: the two bits
/// of its header that say what body follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShmExtEncoding {
    /// No body.
    Unit,
    /// One integer.
    Z64,
    /// A length and bytes.
    ZBuf,
    /// The fourth value of the two bits, which no encoding names.
    Reserved,
}

impl ShmExtEncoding {
    fn of(header: u8) -> Self {
        match header & crate::ext_header::EXT_ENC_MASK {
            crate::ext_header::EXT_ENC_UNIT => ShmExtEncoding::Unit,
            crate::ext_header::EXT_ENC_Z64 => ShmExtEncoding::Z64,
            crate::ext_header::EXT_ENC_ZBUF => ShmExtEncoding::ZBuf,
            _ => ShmExtEncoding::Reserved,
        }
    }
}

/// WHAT A SESSION'S HANDSHAKE SAID ABOUT SHARED MEMORY, message by message.
///
/// zenoh sets up shared memory inside the four handshake messages, each
/// carrying a `Shm` (`0x2`) extension or not
/// (`io/zenoh-transport/src/unicast/establishment/ext/shm/auth.rs` @ `impl<'a> OpenFsm for &'a ShmFsm<'a> {`):
/// the opener names its segment in the InitSyn; the acceptor answers in the
/// InitAck only when it could open that segment, with a challenge and its own
/// segment; the opener answers that challenge in the OpenSyn only when it could
/// open the acceptor's; the acceptor acknowledges in the OpenAck only when the
/// challenge held. A session uses shared memory when the exchange went all the
/// way, and a capture of it shows where it stopped.
///
/// THE OPEN'S EXTENSION IS ALSO WHAT TELLS TWO RELEASES APART, under one
/// protocol version. Release 1.9.0 declares it an integer
/// (zenoh-protocol 1.9.0, `open::ext::Shm` as `zextz64!(0x2, false)`), the
/// challenge in the OpenSyn and `1` in the OpenAck; the pinned release declares
/// it a buffer (`commons/zenoh-protocol/src/transport/open.rs` @ `pub type Shm = zextzbuf!(0x2, false);`)
/// holding the challenge and the handoff counters. The Init's extension is a
/// buffer in both and does not tell them apart. So each Open's encoding is
/// kept as the wire wrote it, and two that differ are two releases that cannot
/// set up shared memory together.
///
/// Each message is recorded once, the first of its kind the observer reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShmHandshake {
    /// Whether the InitSyn carried the extension; `None` until one was read.
    pub init_syn: Option<bool>,
    /// Whether the InitAck carried it; `None` until one was read.
    pub init_ack: Option<bool>,
    /// The OpenSyn's extension, `Some(None)` when it carried none; `None` until
    /// one was read.
    pub open_syn: Option<Option<ShmExtEncoding>>,
    /// The OpenAck's, as [`Self::open_syn`].
    pub open_ack: Option<Option<ShmExtEncoding>>,
}

impl ShmHandshake {
    /// Nothing read yet.
    pub const UNSEEN: ShmHandshake = ShmHandshake {
        init_syn: None,
        init_ack: None,
        open_syn: None,
        open_ack: None,
    };

    /// The encoding of the last entry at the extension's id: upstream's decoders assign each
    /// entry they meet (`commons/zenoh-codec/src/transport/init.rs` @ `ext_shm = Some(s);`), so
    /// a message that repeats the extension says what its last entry says.
    fn extension(extensions: &[ExtEntryOwned]) -> Option<ShmExtEncoding> {
        extensions
            .iter()
            .rev()
            .find(|e| crate::ext_header::ext_id(e.header) == est_ext::SHM)
            .map(|e| ShmExtEncoding::of(e.header))
    }

    fn fold_init(&mut self, is_ack: bool, extensions: &[ExtEntryOwned]) {
        let slot = if is_ack {
            &mut self.init_ack
        } else {
            &mut self.init_syn
        };
        if slot.is_none() {
            *slot = Some(Self::extension(extensions).is_some());
        }
    }

    fn fold_open(&mut self, is_ack: bool, extensions: &[ExtEntryOwned]) {
        let slot = if is_ack {
            &mut self.open_ack
        } else {
            &mut self.open_syn
        };
        if slot.is_none() {
            *slot = Some(Self::extension(extensions));
        }
    }

    /// Whether the session set up shared memory: `Some(true)` when both Opens
    /// carried the extension in one encoding, `Some(false)` when a message of
    /// the exchange carried none or the two Opens' encodings differ, `None`
    /// while the messages read so far leave it open.
    pub fn established(&self) -> Option<bool> {
        if self.init_syn == Some(false)
            || self.init_ack == Some(false)
            || self.open_syn == Some(None)
            || self.open_ack == Some(None)
        {
            return Some(false);
        }
        match (self.open_syn, self.open_ack) {
            (Some(Some(a)), Some(Some(b))) => Some(a == b),
            _ => None,
        }
    }
}

/// R2206 (open-debt item 561) — WHICH COORDINATE [`PassiveFrame::stream_offset`]
/// is in, said by the caller that chose it.
///
/// # Why the number cannot say this for itself
///
/// `stream_offset` has carried two meanings since the datagram path was added:
/// a byte offset into one direction's reassembled stream, and an INDEX handed
/// in by a caller that has no stream — [`PassiveSession::next_datagram_on`]
/// takes the coordinate as an argument precisely because a datagram link has no
/// byte position of its own. They are small integers either way and cannot be
/// told apart by looking, which is the whole reason the capture layer publishes
/// an `anchor_space` beside the anchor.
///
/// It published it from a SECOND place: a match over the message lists,
/// written by hand, with nothing joining it to the caller that actually chose
/// the number. Item 561 is what that cost — the serial line feeds
/// `next_datagram_on` with a capture PACKET INDEX and was labelled
/// `StreamBytes`, so a consumer told to switch on the field was told the wrong
/// thing, in exactly the field that exists to stop it guessing.
///
/// So the discriminant travels WITH the number, set where the number is chosen.
/// There is one place that constructs a [`PassiveFrame`] and two callers that
/// hand it a coordinate; each of the two says which space it is in, and no
/// layer above gets a second opinion to keep in step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OffsetSpace {
    /// An INDEX the caller supplied — a capture packet's position, counting
    /// from zero. Global to the capture, so two such anchors are comparable
    /// across lists. It must not be added to a byte span.
    PacketIndex,
    /// A byte offset within one direction of this flow's stream, counted from
    /// the first byte the observer was given. Absolute only within that
    /// direction of that list.
    StreamBytes,
}

/// R2206 (open-debt item 561) — A COORDINATE AND THE SPACE IT IS IN, together,
/// because separately is how item 561 happened.
///
/// The two were separate for as long as the datagram path existed: a caller
/// handed in a `usize` and something else, one crate away, decided what kind of
/// number it had been. This type is the seam where that stops — the observer's
/// framing walk takes ONE argument for the anchor, so a caller cannot supply
/// the number and leave the space to be guessed later.
///
/// [`PassiveFrame`] still carries the two as separate fields. That is not an
/// inconsistency: dozens of readers index `stream_offset` and folding it into a
/// struct would be a churn with no invariant behind it — the invariant is about
/// what a PRODUCER may leave unsaid, and a produced frame has already said it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    /// The number: a byte offset or an index, per [`Self::space`].
    pub offset: usize,
    /// Which of the two [`Self::offset`] is.
    pub space: OffsetSpace,
}

impl Anchor {
    /// A byte offset within one direction of a stream.
    pub const fn bytes(offset: usize) -> Self {
        Self {
            offset,
            space: OffsetSpace::StreamBytes,
        }
    }

    /// An index the caller supplied — a capture packet's position.
    pub const fn packet(index: usize) -> Self {
        Self {
            offset: index,
            space: OffsetSpace::PacketIndex,
        }
    }
}

/// What the caller of the framing walk knows about where a unit came from: its
/// coordinate, the width of the length prefix it was framed with, and when its
/// bytes were captured.
///
/// One argument rather than three because they are one fact about one unit, and
/// the walk's signature was at clippy's bound before the third arrived. The
/// bound was right: a coordinate, a prefix width and a clock reading that travel
/// together cannot be handed to the walk from two different units.
struct UnitSource<'a> {
    /// Where the unit sits, and in which space.
    anchor: Anchor,
    /// The bytes of length prefix ahead of the unit's body, `0` for a datagram.
    prefix_width: usize,
    /// When a byte was captured, asked by how far it stands from the unit's
    /// FIRST byte (the length prefix of a stream unit; a datagram has none, and
    /// its answer is the same everywhere). `None` where the caller cannot say.
    instant_of: &'a dyn Fn(usize) -> Option<u64>,
}

/// One decoded transport message plus where it sat in its direction's stream.
#[derive(Debug)]
pub struct PassiveFrame {
    /// The direction this frame travelled.
    pub direction: Direction,
    /// Byte offset of the frame's LENGTH PREFIX within that direction's
    /// stream, counted from the first byte the observer was given. The anchor
    /// a capture-side layer (G1) maps back to a packet.
    ///
    /// ⚠ R2206 — OR AN INDEX. Read it according to [`Self::offset_space`],
    /// which is on this struct for the reason that field's own doc gives.
    pub stream_offset: usize,
    /// R2206 (open-debt item 561) — which coordinate [`Self::stream_offset`] is
    /// in, from the caller that chose it. See [`OffsetSpace`].
    pub offset_space: OffsetSpace,
    /// R311y631 (§1.2b) — position of this message WITHIN its framing unit,
    /// counted from zero.
    ///
    /// [`Self::stream_offset`] names the framing unit and stops there: on a
    /// datagram link it is a packet index, so every message batched into one
    /// packet carries the same value. That was unambiguous only while a framing
    /// unit held exactly one message, which is not what either reference
    /// implementation does — both walk the unit to its end
    /// (`zenoh-transport-1.5.0/src/multicast/rx.rs:287`,
    /// `vendor/zenoh-pico/src/transport/multicast/rx.c:68-77`). This is the
    /// second coordinate that keeps two messages of one batch distinguishable.
    ///
    /// A separate field rather than a finer `stream_offset`, because the two
    /// answer different questions and one of them is already load-bearing: a
    /// capture-side layer maps `stream_offset` back to a packet
    /// (`wz-capture`'s run map), and moving it to name a byte inside the unit
    /// would silently change what every existing consumer of that anchor
    /// resolves.
    pub batch_index: usize,
    /// R311y645 (§1.1n / §4.37) — byte offset of this transport message within
    /// its framing unit, counted from zero.
    ///
    /// [`Self::batch_index`] beside it is the ORDINAL of the same message, and
    /// the two come apart the moment a unit's messages differ in length: the
    /// second message of every unit has ordinal `1` and a different offset in
    /// each. R311y641 computed this coordinate at the record layer and
    /// deliberately did NOT keep the transport one, because at that point
    /// nothing consumed it and a second coordinate with no consumer is the
    /// defect R311y639 closed elsewhere.
    ///
    /// What made it worth keeping is `Self::batch_base`: without this, a
    /// record's offset can only be stated against the payload it happened to
    /// sit in, and "at the front of the payload" was being read as "at the
    /// front of the unit".
    pub unit_offset: usize,
    /// R311y645 (§1.1n / §4.37) — where the bytes behind [`Carried::Batch`]
    /// begin within THIS MESSAGE, or `None` when those bytes were never on the
    /// wire in that form.
    ///
    /// Message-relative and not unit-relative, so that each of these two fields
    /// states ONE measured fact rather than a sum: this is the width of the
    /// header, the sn and the ext chain ahead of the payload (zero for a
    /// bare lowlatency network body), and
    /// [`Self::unit_offset`] is where the message itself stands. A consumer
    /// wanting a record's place in the unit adds them (`wz-capture`'s
    /// `agg::record_unit_offset` is that one door).
    ///
    /// `None` is not "this frame carried no batch". It is the honest answer for
    /// the three cases where a wire coordinate does not survive: a message that
    /// carries no network body, a batch decompressed out of an lz4 body, and a
    /// batch REASSEMBLED from the payloads of several fragments. The last two
    /// produce a buffer that exists only inside this reader, so a record within
    /// it has an offset into that buffer and NO offset into the capture —
    /// handing out the buffer's offset is how a fabricated coordinate gets read
    /// as a measured one.
    pub batch_offset: Option<usize>,
    /// Width of the length prefix that framed it — recorded rather than
    /// recomputed, since the width can change between frames on the same
    /// stream.
    ///
    /// Recorded on every message of a batch, not only the first: the prefix
    /// framed the whole unit, so it is the width this message arrived under.
    pub prefix_width: usize,
    /// R311y687 (§1.1n) — the length the prefix DECLARED, in bytes.
    ///
    /// # Why the reader should not read it again
    ///
    /// Recorded for the same reason [`Self::prefix_width`] is, and it closes
    /// the last place outside this module that knew how a zenoh stream is
    /// framed. `wz-analyze` re-read the two prefix bytes to find where the unit
    /// ended, which made the framing rule live in two crates -- and the copy
    /// was not merely redundant, it was WRONG about a batch: it sliced from the
    /// unit's start for every message in it, so the second message of a unit
    /// was walked as the first.
    ///
    /// Like `prefix_width`, it is on every message of the unit rather than the
    /// first: the prefix framed the whole unit, so it is the length this
    /// message arrived under, and [`Self::unit_offset`] is where inside it this
    /// message stands.
    pub unit_len: usize,
    /// Where the bytes this message's framing unit was read from END, in the
    /// space [`Self::stream_offset`] is in, exclusive; `None` on a datagram
    /// link, whose anchor names a packet and has no end.
    ///
    /// # Why it is not `stream_offset + prefix_width + unit_len`
    ///
    /// That sum is the end of a plain unit only. An lz4 batch's
    /// [`Self::unit_len`] is the length of the bytes this reader made, not of
    /// the bytes on the wire, and a unit a layer below this observer framed
    /// (a WebSocket message, the plaintext of TLS records) occupies more of the
    /// stream than its body: frame headers, masks, record headers and tags.
    /// This observer writes the end of what it was handed, and a layer that
    /// framed the unit and then moves [`Self::stream_offset`] into its own
    /// space moves this with it. What reads it is the question "which packets
    /// carried this message", which needs both ends.
    pub wire_end: Option<usize>,
    /// The decoded transport message, or the decode error.
    pub frame: Result<InboundFrame, InboundParseError>,
    /// The flow context AS OF this frame (after folding it in). Copied rather
    /// than borrowed so a consumer can keep a decoded frame beside the
    /// contract it was read under.
    pub context: FlowContext,
    /// R311y585 (A5) — the frame's wire length exceeded the `batch_size` the
    /// InitAck agreed to.
    ///
    /// A PROTOCOL VIOLATION by the sender, and the first consumer the
    /// negotiated ceiling ever had: it was decoded, stored, and read by
    /// nothing. `false` whenever no InitAck was observed — an unknown ceiling
    /// cannot be exceeded, and reporting a violation against a ceiling this
    /// observer guessed would be worse than reporting none.
    ///
    /// Not an error: the frame decoded, and a dissector shows it with the
    /// violation flagged rather than dropping it. Dropping is what makes a
    /// non-conforming peer invisible.
    ///
    /// On a link with no handshake the ceiling is the batch size the sender's
    /// own JOIN states ([`FlowContext::batch_size_of`]): a group negotiates
    /// nothing, every member must state the same size
    /// (`io/zenoh-transport/src/multicast/rx.rs` @ `if join.batch_size != batch_size {`),
    /// and a sender that exceeds what it stated breaks its own word.
    pub exceeds_negotiated_batch: bool,
    /// Whether what this message carried is still what was sent. A reader of
    /// content asks here first: see [`Body`].
    pub body: Body,
    /// How many bytes of the payload this row ends in were left unread, which a
    /// reader asks for (`Messages::by_front`) and no other reading does.
    ///
    /// The payload is the LAST record's, and of a `Fragment` that completed no
    /// message the piece it carries. The bytes that were read are what was sent,
    /// up to where they stop, and every span and length of the row is the
    /// whole's but one: the decoded message's own `payload_len` counts the bytes
    /// it holds.
    pub payload_unread: usize,
    /// R311y583 (A2) — what this frame carried ABOVE the transport layer.
    ///
    /// Before A2 the tracker stopped here and every consumer re-did the same
    /// three connections itself: decompress the body when the session
    /// negotiated it, walk the batch, and drive a chain over Fragments. All
    /// three need the negotiated context, which is the thing this type exists
    /// to hold, so leaving them out made the context inferred and then unused
    /// by its own crate.
    pub carried: Carried,
    /// R311y608 — this message cannot occur on the link that carried it, so it
    /// was decoded and reported but NOT folded into the session context.
    ///
    /// True for an INIT or an OPEN on a multicast-capability link (see
    /// [`PassiveSession::next_datagram_on`]), and for a JOIN on a link with a
    /// handshake, a stream link included: each kind of link refuses the
    /// other's establishment message (`inadmissible_on`).
    ///
    /// A flag rather than an error, for the reason
    /// [`Self::exceeds_negotiated_batch`] is one: the bytes decoded, and what
    /// makes them worth showing is precisely that they arrived where they
    /// cannot belong.
    pub inadmissible_on_link: bool,
    /// R311y609 (C12) — what this frame's SEQUENCE NUMBER says about what the
    /// reader did not see. `None` for every message that carries no SN
    /// (handshake, keepalive, close, join).
    #[cfg(feature = "codec-frame")]
    pub sn_verdict: Option<SnVerdict>,
    /// R311y609 — set on the first frame after a resynchronisation, and on no
    /// other. `None` on a stream that never lost its framing, and always
    /// `None` on a datagram link, which has no framing to lose.
    pub resync: Option<StreamResync>,
    /// R311y615 (§1.1f) — the capture clock as of this frame, or `None` when
    /// the byte source never supplied one.
    ///
    /// # Why it is here and not left to the caller
    ///
    /// The instant reached [`PassiveSession`] from R311y594 on and was spent
    /// entirely on expiring reassembly chains; nothing handed it back. A
    /// consumer therefore held decoded frames with no time attached to them and
    /// could not answer any question of the form "how long between these two" —
    /// which is every question an exchange plane asks. Re-deriving it outside
    /// meant tracking, per direction, which packet produced which frame, and a
    /// stream frame does not correspond to a packet at all.
    ///
    /// # What it measures, and what it does not
    ///
    /// The instant THIS OBSERVER saw the bytes. On a tap beside the querier
    /// that is the querier's round trip to within the tap's own delay; on a tap
    /// beside the responder it is not, and no arithmetic here can tell the two
    /// apart. A latency computed from these is a latency AT THE VANTAGE POINT,
    /// which is the honest claim and the only one a passive reader can make.
    ///
    /// # Which bytes, and which instant of them
    ///
    /// The instant of the packet that carried the record's FIRST byte, the byte
    /// its row's `first_byte` names (`stream_offset + prefix_width +
    /// unit_offset` on a byte stream), and no other. It is not the instant the
    /// record was completed, and it is not the instant this reader got round to
    /// decoding it: a record that spans two packets reports the first one's
    /// instant, and a record decoded long after its packet (it waited behind a
    /// hole in the byte stream, or for the end of the capture) reports the
    /// instant it was captured at. Two messages of one batch can therefore
    /// differ, when the batch crosses a packet boundary between them.
    ///
    /// A message whose bytes are not on the wire (it was decompressed out of an
    /// lz4 batch, and its row has no `first_byte`) takes the instant of its
    /// batch's first byte.
    ///
    /// A byte stream states the instants through
    /// [`PassiveSession::next_frame_with`]. A source that does not (plain
    /// [`PassiveSession::next_frame`], and the datagram entry points, where the
    /// datagram IS the packet) gets the observer's own clock as of the call,
    /// which is the instant of the last byte it was pushed.
    ///
    /// This is the millisecond reading of [`Self::observed_at_ns`]: that value
    /// divided by [`NANOS_PER_MILLI`], rounded down, and `None` exactly when it
    /// is.
    pub observed_at_ms: Option<u64>,
    /// The same instant as [`Self::observed_at_ms`], to the nanosecond the
    /// capture recorded it at (a classic pcap's microsecond digits are carried,
    /// a nanosecond file's all nine).
    ///
    /// # Why both exist
    ///
    /// The clock was kept in milliseconds until the sub-millisecond digits of a
    /// capture's timestamps became something a consumer measured with: a
    /// round trip of 0.575 ms read as 1 ms, because two truncated readings were
    /// subtracted. Every older consumer reads the millisecond field and
    /// keeps the value it always had; a consumer that wants the digits reads
    /// this one. They are one fact, written in one place, and a test holds them
    /// together.
    pub observed_at_ns: Option<u64>,
    /// R311y611 — flag bits this header set that its own MID does not define.
    ///
    /// Zero for every conforming sender, and that is the point: reserved bits
    /// are reserved, so a non-zero value says the peer's wire-spec vintage is
    /// not this reader's. A differential oracle must NAME that rather than
    /// swallow it — and, before R311y611, the stream path did neither: it
    /// called the frame a loss of framing and skipped past real data, while the
    /// datagram path over the same bytes decoded it without comment.
    ///
    /// Always zero on the datagram path, which has no such gate to disagree
    /// with.
    pub reserved_header_bits: u8,
    /// R311y630 (§14.1) — the extension identity that makes this frame
    /// inadmissible to a conforming PARTICIPANT: the chain carries it with the
    /// mandatory marker set and the message's extension space does not define
    /// it, so both upstream implementations refuse the whole message
    /// ([`crate::ext_admit`]).
    ///
    /// `None` for a conforming sender, and for a MID this build cannot name —
    /// the two are told apart by [`PassiveFrame::frame`] itself, which is
    /// `Unknown` in the second case.
    ///
    /// Reported rather than swallowed, and reported rather than turned into a
    /// refusal, because those are the observer's two failure modes and this
    /// field is what avoids both. Swallowing it makes the analyzer quieter
    /// than either implementation about a frame neither would accept;
    /// refusing it would delete the analyzer's ability to SAY what is wrong,
    /// which is the one thing a capture reader can contribute that a
    /// participant cannot. A participant reading the same decode gets its
    /// refusal from [`crate::inbound::inbound_to_fsm_event`].
    ///
    /// Genre note: this is a fact about the SENDER, like
    /// [`PassiveFrame::reserved_header_bits`] beside it, not a shortfall in
    /// the reader's own rows — so it does not belong in a completeness
    /// verdict, and the capture layer's `is_complete` deliberately does not
    /// consult it.
    pub undefined_mandatory_ext: Option<u8>,
    /// The message names a zid no node has (an Init or a Join whose zid is
    /// zero): a participant refuses it where it reads it
    /// ([`crate::parse_error::InboundParseError::InvalidZid`]); the observer
    /// reads it, keeps the row, and says so here. Why, in full, is
    /// [`InboundFrame::names_no_zid`] of the row's frame. A fact about the
    /// SENDER, like [`Self::undefined_mandatory_ext`].
    pub names_no_zid: bool,
    /// This message's OWN bytes, when the batch it came out of was
    /// lz4 on the wire; `None` for every message read straight off the wire.
    ///
    /// # Why the message carries them
    ///
    /// A message read off the wire is found again by its coordinate —
    /// [`Self::stream_offset`], [`Self::prefix_width`], [`Self::unit_offset`] —
    /// and a consumer slices it out of the capture. A decompressed message has
    /// no such place: its bytes exist only in the buffer this reader made, and
    /// that buffer is gone when the unit's walk returns. So [`Self::unit_offset`]
    /// and [`Self::unit_len`] index THAT buffer, not the capture, and this field
    /// is the only way to reach the bytes they describe. `Some` is also the
    /// signal to a consumer that the coordinate is not a capture position.
    ///
    /// The message alone and not the batch: a batch of N messages would
    /// otherwise be copied N times.
    pub decompressed: Option<Vec<u8>>,
    /// Whether the framing unit this message came out of was read WHOLE: every
    /// message of it decoded and every byte of it was accounted for.
    ///
    /// The same for every message of a unit. It is what lets a version-bearing
    /// message count as evidence that the bytes are zenoh (see
    /// [`VersionEvidence`]), and what lets an Init or a Join name a node: a
    /// message that opens a unit of arbitrary bytes and happens to decode is not
    /// followed by more messages that end where the unit ends.
    pub unit_read_whole: bool,
    /// For a message refused as [`InboundParseError::ForeignVersion`], what the
    /// decode read of it before the refusal: which message, its zid, and
    /// whether it took its whole unit alone. `None` for every other message.
    /// See [`crate::foreign_version`].
    pub foreign_version: Option<crate::foreign_version::ForeignVersionMessage>,
}

/// The facts [`PassiveFrame::foreign_version`] keeps of `frame`, decoded under
/// this reader's layout and announcing `version`. `None` for a message that
/// carries no version.
fn foreign_version_message(
    frame: &InboundFrame,
    version: u8,
    whole: bool,
) -> Option<crate::foreign_version::ForeignVersionMessage> {
    use crate::foreign_version::{ForeignVersionMessage, VersionBearing};
    let (kind, zid) = match frame {
        InboundFrame::Init { is_ack, body, .. } => (
            if *is_ack {
                VersionBearing::InitAck
            } else {
                VersionBearing::InitSyn
            },
            body.zid.as_slice().to_vec(),
        ),
        #[cfg(feature = "codec-join")]
        InboundFrame::Join { body, .. } => (VersionBearing::Join, body.zid.as_slice().to_vec()),
        _ => return None,
    };
    Some(ForeignVersionMessage {
        version,
        kind,
        zid: Some(zid),
        whole,
    })
}

/// R311y609 (C12) — what the observer makes of ONE data frame's sequence
/// number, judged against the previous frame on the SAME conduit.
///
/// The conduit is `(priority, reliability)`, not the direction: zenoh mints
/// one SN series per `(Priority, Reliability)` pair
/// (`io/zenoh-transport/src/unicast/universal/rx.rs`, the shape
/// [`crate::sn::RxSn`] mirrors on the participant side), so judging a
/// direction's frames on one counter would read every interleave of two
/// conduits as a gap and every return to the first as a rewind. A verdict
/// like that looks decisive and is arbitrary.
#[cfg(feature = "codec-frame")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnVerdict {
    /// No InitAck (or JOIN) was observed, so the ring MASK is unknown.
    ///
    /// NOT a defaulted verdict, for the reason
    /// [`Carried::FragmentWithoutResolution`] is not one: a mask too wide
    /// reads a wraparound as a gap and one too narrow reads a gap as a
    /// wraparound. The ordinary cause is a capture that started mid-session.
    ///
    /// It stays the word for a Fragment whose chain IS followed without the
    /// ring. Following a chain says a continuation was the next integer
    /// (`reassembly_dispatch::SnRing::Unknown`); it does not say the frame
    /// arrived in order relative to a ring this reader never saw, which is what
    /// a verdict is.
    WithoutResolution,
    /// The first frame seen on this conduit — a BASELINE, not a judgement.
    /// A reader that started mid-session cannot know what came before it.
    Baseline,
    /// Exactly one step after the previous frame on this conduit.
    Continuous,
    /// `missing` frames the SENDER numbered between the previous frame on
    /// this conduit and this one never reached this reader.
    ///
    /// The wire's own loss accounting, and a DIFFERENT question from
    /// [`StreamResync::skipped`] (bytes this reader could not parse) or from
    /// a capture engine's own drop counter (packets the kernel never handed
    /// over). A capture whose three numbers disagree is telling you where the
    /// loss happened.
    Gap {
        /// How many SNs the sender used and this reader never saw.
        missing: u64,
        /// The hole those SNs make: this gap's place among its direction's
        /// gaps, from 1 (what [`SnAccounting::gaps`] reads once it is
        /// counted). A frame that later fills one of them is
        /// [`Self::Reordered`] and names the same hole.
        hole: u64,
    },
    /// The same SN as the previous frame on this conduit: a retransmission,
    /// or a capture that recorded one packet twice.
    Duplicate,
    /// Behind the previous frame, or past the forward half-window — reorder,
    /// or a stale datagram. Named apart from [`Self::Gap`] because a
    /// participant DROPS these ([`crate::sn::RxSn::admit`]) and an observer
    /// must not count them as loss.
    ///
    /// A frame behind the previous one whose SN a [`Self::Gap`] skipped and
    /// no frame has filled yet is [`Self::Reordered`] instead, while this
    /// reader still tracks the hole.
    OutOfWindow,
    /// Behind the previous frame on this conduit, with an SN an earlier
    /// [`Self::Gap`] skipped: the frame was not lost, it arrived after frames
    /// the sender numbered later. A participant drops it as it drops any frame
    /// behind its window ([`crate::sn::RxSn::admit`]).
    ///
    /// Each SN fills its hole once: a second copy of it reads as
    /// [`Self::OutOfWindow`]. A hole is tracked while the conduit's last frame
    /// is less than the ring's backward window past it and while the bound of
    /// open holes per direction keeps it ([`SnAccounting::untracked`]).
    Reordered {
        /// The hole filled: the `hole` of the [`Self::Gap`] that skipped
        /// this SN, in the same direction.
        hole: u64,
        /// The SN filled, reduced to the ring.
        sn: u64,
        /// SNs of that hole still unfilled once this frame filled its own, of
        /// those this reader still tracks: `0` says the hole is closed, unless
        /// part of it left tracking for the bound.
        remaining: u64,
    },
}

/// R311y609 (C12) — cumulative per-direction sequence-number accounting.
#[cfg(feature = "codec-frame")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SnAccounting {
    /// Data frames (Frame + Fragment) seen in this direction.
    pub frames: u64,
    /// Frames the sender numbered and this reader had not seen when the next
    /// frame on their conduit arrived, summed over every [`SnVerdict::Gap`].
    /// A frame that arrives after that, into the hole, is counted here as well
    /// as in [`Self::reordered`]: see there for what became of each.
    pub missing: u64,
    /// How many gaps that total is spread across — one gap of 100 and a
    /// hundred gaps of 1 are different captures.
    pub gaps: u64,
    /// [`SnVerdict::Duplicate`] count.
    pub duplicates: u64,
    /// [`SnVerdict::OutOfWindow`] count.
    pub out_of_window: u64,
    /// Frames judged [`SnVerdict::WithoutResolution`] — the size of the
    /// UNJUDGED population, without which `missing = 0` is unreadable.
    pub without_resolution: u64,
    /// [`SnVerdict::Reordered`] count: frames that arrived late into a hole a
    /// gap left.
    ///
    /// `missing` is what the gaps skipped when each was judged, so it counts
    /// these frames too; a row is never revised. The four counts below split
    /// it by what became of each skipped SN:
    /// `missing = reordered + unfilled + pending + untracked`, until a sum
    /// saturates. The SNs lost to the reader are `missing - reordered` once
    /// the flow is over, of which `untracked` is the part this reader cannot
    /// vouch for.
    pub reordered: u64,
    /// SNs a gap skipped that no frame filled before the hole closed for good:
    /// the conduit's last frame moved more than the ring's backward window
    /// past them (a frame carrying one would now read as ahead), the sender's
    /// SNs started again or its ring changed, or the flow ended
    /// ([`Self::ended`]).
    pub unfilled: u64,
    /// SNs a gap skipped that are still open: a later frame can fill them.
    pub pending: u64,
    /// SNs a gap skipped that left tracking unfilled because the direction
    /// held more open holes than this reader keeps (eight runs, a hole split
    /// by a fill in its middle being two): a frame that fills one later reads
    /// as [`SnVerdict::OutOfWindow`], so whether they arrived is not known.
    /// The oldest go first.
    pub untracked: u64,
}

#[cfg(feature = "codec-frame")]
impl SnAccounting {
    /// The accounting of a flow that is over: every hole still open stays
    /// unfilled.
    pub fn ended(self) -> SnAccounting {
        SnAccounting {
            unfilled: self.unfilled.saturating_add(self.pending),
            pending: 0,
            ..self
        }
    }
}

/// Per direction, how many data frames took the NEXT INTEGER after the previous
/// frame on their conduit and how many did not, judged with or without a ring.
///
/// A different question from [`SnAccounting`], which is the wire's loss
/// accounting and refuses to judge without the ring
/// ([`SnVerdict::WithoutResolution`]): a mask too wide or too narrow would
/// misread a wraparound or a gap. "The next integer" needs no mask, which is the
/// rule `reassembly_dispatch::SnRing::Unknown` applies to a chain it follows
/// without a ring, and it is what a sequence counter of another protocol
/// rarely satisfies by chance. So a session the capture joined after its
/// handshake still says something about whether its bytes are zenoh.
///
/// With a ring, a [`SnVerdict::Continuous`] frame `follows` and a gap, a
/// duplicate or a frame out of the window `breaks`. Without one, a frame whose SN
/// is the previous one plus one `follows` and any other value `breaks`, a
/// wraparound included. A conduit's first frame is neither.
#[cfg(feature = "codec-frame")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SnSteps {
    /// Frames one step after the previous frame on their conduit.
    pub follows: u64,
    /// Frames with an earlier frame on their conduit that are not one step
    /// after it.
    pub breaks: u64,
}

#[cfg(feature = "codec-frame")]
impl SnSteps {
    /// Two directions, or two sessions, together.
    pub fn and(self, other: SnSteps) -> SnSteps {
        SnSteps {
            follows: self.follows.saturating_add(other.follows),
            breaks: self.breaks.saturating_add(other.breaks),
        }
    }
}

/// R311y608 — does the link a datagram arrived on have a HANDSHAKE?
///
/// Named after what it decides rather than after the link kind, because the
/// two links that answer [`Self::Absent`] have nothing else in common: UDP
/// multicast is IP and raweth is L2 with no addresses this layer can read. What
/// they share is pico's multicast receive path, which is the whole content of
/// the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkHandshake {
    /// A unicast link. INIT and OPEN establish the session on it — the shape
    /// every `tcp/...`, `udp/...` unicast, vsock and ws link takes.
    Present,
    /// A multicast-capability link: UDP multicast, or pico's raweth. There is
    /// no handshake to observe, and an INIT or OPEN seen here is discarded by
    /// every real participant.
    Absent,
}

/// Is this one of the two messages a multicast-capability link discards?
///
/// Written over the DECODED frame rather than over the MID byte, so a build
/// without `codec-init-body` — where those bytes come back
/// `Unknown { mid: 0x01 }` — answers `false` and folds nothing either way. The
/// alternative, masking the header here, would have this function claim
/// knowledge of a message the build cannot name.
fn is_handshake_message(frame: &InboundFrame) -> bool {
    match frame {
        #[cfg(feature = "codec-init-body")]
        InboundFrame::Init { .. } => true,
        #[cfg(feature = "codec-open-body")]
        InboundFrame::Open { .. } => true,
        _ => false,
    }
}

/// Is `frame` a message no participant on a link of this kind accepts?
///
/// The two kinds refuse each other's establishment message. A link with no
/// handshake discards an INIT and an OPEN ([`is_handshake_message`]). A link
/// with one has no use for a JOIN: upstream's unicast receiver acts on a
/// Frame, a Fragment, a Close and a KeepAlive and only logs any other
/// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `TransportBody::KeepAlive(KeepAlive { .. }) => {}`),
/// and wz's own maps it to a framing error
/// ([`crate::inbound::inbound_to_fsm_event`]). Folding one there would let a
/// stray JOIN restate the ring the InitAck set.
fn inadmissible_on(handshake: LinkHandshake, frame: &InboundFrame) -> bool {
    match handshake {
        LinkHandshake::Absent => is_handshake_message(frame),
        #[cfg(feature = "codec-join")]
        LinkHandshake::Present => matches!(frame, InboundFrame::Join { .. }),
        #[cfg(not(feature = "codec-join"))]
        LinkHandshake::Present => false,
    }
}

/// Whether the bytes a message carried are still held.
///
/// A holder bounded in bytes lets go of the oldest bodies and keeps their rows
/// ([`crate::passive_messages::MessageList::let_go_oldest_body`]). Such a
/// row's coordinates, headers, keys and lengths are what was sent; the bytes of
/// its payloads are a stand-in of the same length, and a reader that would say
/// something of their content says instead that they were let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Body {
    /// Every byte the message carried reads as it was sent, a message that
    /// carried none included.
    #[default]
    Held,
    /// The content was let go.
    LetGo {
        /// How many bytes of it went.
        bytes: u64,
    },
}

impl Body {
    /// The body of a message `bytes` of whose content went.
    pub(crate) fn less(bytes: u64) -> Self {
        if bytes == 0 {
            Self::Held
        } else {
            Self::LetGo { bytes }
        }
    }

    /// Whether the content was let go.
    pub fn is_let_go(self) -> bool {
        matches!(self, Self::LetGo { .. })
    }
}

/// Whether `message` is a declaration: a record with no body, which the rows after
/// it are read by.
fn declares(message: &crate::network_message::NetworkMessage) -> bool {
    match message {
        #[cfg(feature = "codec-declare")]
        crate::network_message::NetworkMessage::Declare(_) => true,
        _ => false,
    }
}

impl PassiveFrame {
    /// Whether a payload of `len` bytes this row carries was let go: its bytes
    /// are then a stand-in and not what was sent. A payload too short to be
    /// worth letting go stays, whatever became of the rest of the row.
    pub fn payload_let_go(&self, len: usize) -> bool {
        self.body.is_let_go() && len >= crate::unit_skeleton::LEAST_BODY
    }

    /// How many bytes of record `record`'s payload were left unread: see
    /// [`Self::payload_unread`].
    pub fn payload_unread_of(&self, record: usize) -> usize {
        let records = match &self.carried {
            Carried::Batch(batch) => batch.messages.len(),
            #[cfg(feature = "reassembly")]
            Carried::Reassembled { batch, .. } => batch.messages.len(),
            _ => 0,
        };
        if records.checked_sub(1) == Some(record) {
            self.payload_unread
        } else {
            0
        }
    }

    /// Make this row, read out of a unit cut short, the row of the unit that was
    /// sent: the row's message begins `sent` and its last payload goes on for
    /// `unread` bytes past it.
    #[cfg(feature = "dissect")]
    pub(crate) fn of_a_longer_message(&mut self, sent: &[u8], unread: usize) {
        // The payload of a row that completed a message is that message's.
        self.payload_unread = match &self.carried {
            #[cfg(feature = "reassembly")]
            Carried::Reassembled { .. } => 0,
            _ => unread,
        };
        let tail = |len: usize| {
            let from = sent.len().saturating_sub(len);
            sent.get(from..).unwrap_or_default().to_vec()
        };
        match &mut self.frame {
            Ok(InboundFrame::Frame { payload, .. }) => *payload = tail(payload.len()).into(),
            Ok(InboundFrame::Network { payload }) => *payload = tail(payload.len()),
            _ => {}
        }
        if let Carried::Batch(batch) = &mut self.carried {
            batch.ends_later(unread);
        }
    }

    /// [`Self::of_a_longer_message`] for the message a `Fragment` completed.
    #[cfg(all(feature = "dissect", feature = "reassembly"))]
    pub(crate) fn of_a_longer_join(&mut self, sent: Vec<u8>, unread: usize) {
        if let Carried::Reassembled { batch, joined, .. } = &mut self.carried {
            self.payload_unread = unread;
            *joined = sent;
            batch.ends_later(unread);
        }
    }

    /// Heap bytes the frame holds of what its message carried: the payload it
    /// was read from, the records read out of it (as long together as the bytes
    /// they were read from), and the copies it carries of either.
    pub(crate) fn body_heap(&self) -> usize {
        let payload = match &self.frame {
            Ok(InboundFrame::Frame { payload, .. }) => payload.len(),
            Ok(InboundFrame::Network { payload }) => payload.len(),
            #[cfg(feature = "reassembly")]
            Ok(InboundFrame::Fragment { payload, .. }) => payload.len(),
            _ => 0,
        };
        // A declaration is no part of a body: it stays ([`Self::declared_heap`]).
        let records = |batch: &BatchParse| {
            batch
                .messages
                .iter()
                .zip(&batch.spans)
                .filter(|(message, _)| !declares(message))
                .fold(batch.unparsed_bytes, |sum, (_, (_, len))| {
                    sum.saturating_add(*len)
                })
        };
        let carried = match &self.carried {
            Carried::Batch(batch) => records(batch),
            #[cfg(feature = "reassembly")]
            Carried::Reassembled { batch, joined, .. } => {
                records(batch).saturating_add(joined.len())
            }
            _ => 0,
        };
        payload
            .saturating_add(carried)
            .saturating_add(self.decompressed.as_ref().map_or(0, Vec::len))
    }

    /// The records the message carried, `None` for one that carried none that were
    /// read.
    fn batch(&self) -> Option<&BatchParse> {
        match &self.carried {
            Carried::Batch(batch) => Some(batch),
            #[cfg(feature = "reassembly")]
            Carried::Reassembled { batch, .. } => Some(batch),
            _ => None,
        }
    }

    /// Whether the message carried a declaration.
    pub(crate) fn declares(&self) -> bool {
        self.batch()
            .is_some_and(|batch| batch.messages.iter().any(declares))
    }

    /// Heap bytes the frame holds of the declarations it carried, which stay when
    /// its body goes ([`Self::let_go_of_body`]): each one decoded, and the bytes it
    /// was read from for the text it owns.
    pub(crate) fn declared_heap(&self) -> usize {
        let Some(batch) = self.batch() else {
            return 0;
        };
        let records = batch.messages.iter().zip(&batch.spans);
        records
            .filter(|(message, _)| declares(message))
            .fold(0, |sum, (message, span)| {
                let boxed = match message {
                    #[cfg(feature = "codec-declare")]
                    crate::network_message::NetworkMessage::Declare(declare) => {
                        core::mem::size_of_val(&**declare)
                    }
                    _ => 0,
                };
                [
                    core::mem::size_of_val(message),
                    boxed,
                    core::mem::size_of_val(span),
                    span.1,
                ]
                .into_iter()
                .fold(sum, usize::saturating_add)
            })
    }

    /// Let go of what the message carried, records and all but its
    /// declarations: the end of a row whose unit cannot be read again without its
    /// bodies. A declaration has no body, and what the rows after it are read by
    /// is what it said: without it an id would go on under the key it had. Says how
    /// many bytes of content went, `0` for a message that carried none.
    pub(crate) fn let_go_of_body(&mut self) -> u64 {
        fn declarations_of(batch: &mut BatchParse) -> BatchParse {
            let messages = core::mem::take(&mut batch.messages);
            let spans = core::mem::take(&mut batch.spans);
            let (mut messages, mut spans): (Vec<_>, Vec<_>) = messages
                .into_iter()
                .zip(spans)
                .filter(|(message, _)| declares(message))
                .unzip();
            messages.shrink_to_fit();
            spans.shrink_to_fit();
            BatchParse {
                messages,
                spans,
                halt: None,
                unparsed_bytes: 0,
                next_message_at: None,
            }
        }
        let content = match &mut self.frame {
            Ok(InboundFrame::Frame { payload, .. }) => {
                let len = payload.len();
                *payload = Vec::new().into();
                len
            }
            Ok(InboundFrame::Network { payload }) => core::mem::take(payload).len(),
            #[cfg(feature = "reassembly")]
            Ok(InboundFrame::Fragment { payload, .. }) => core::mem::take(payload).len(),
            // Nothing of it was read, so all of it is content.
            Ok(InboundFrame::Unknown { .. }) | Err(_) => {
                self.unit_len.saturating_sub(self.unit_offset)
            }
            Ok(_) => 0,
        };
        let content = match &mut self.carried {
            Carried::Batch(batch) => {
                *batch = declarations_of(batch);
                content
            }
            // The joined message, whose last piece the frame above held.
            #[cfg(feature = "reassembly")]
            Carried::Reassembled { batch, joined, .. } => {
                *batch = declarations_of(batch);
                core::mem::take(joined).len()
            }
            _ => content,
        };
        if let Some(own) = &mut self.decompressed {
            *own = Vec::new();
        }
        let bytes = content as u64;
        if bytes > 0 {
            self.body = Body::less(bytes);
        }
        bytes
    }

    /// Whether `other` is this row in everything but the content of its
    /// bodies: what a unit read again without them has to give.
    pub(crate) fn reads_alike(&self, other: &Self) -> bool {
        let batch = |frame: &'_ Self| match &frame.carried {
            Carried::Batch(batch) => Some((
                batch.spans.clone(),
                batch.halt,
                batch.unparsed_bytes,
                batch.next_message_at,
                batch
                    .messages
                    .iter()
                    .map(crate::network_message::NetworkMessage::name)
                    .collect::<Vec<_>>(),
            )),
            _ => None,
        };
        self.unit_offset == other.unit_offset
            && self.unit_len == other.unit_len
            && self.batch_offset == other.batch_offset
            && self.frame.as_ref().map(InboundFrame::kind_code).ok()
                == other.frame.as_ref().map(InboundFrame::kind_code).ok()
            && self.context == other.context
            && self.undefined_mandatory_ext == other.undefined_mandatory_ext
            && self.unit_read_whole == other.unit_read_whole
            && core::mem::discriminant(&self.carried) == core::mem::discriminant(&other.carried)
            && batch(self) == batch(other)
    }
}

/// R311y583 (A2) — the layer above a transport frame, as far as an observer
/// can take it.
///
/// Every arm that is not [`Carried::Batch`] names a REASON rather than
/// collapsing to an empty batch. A dissector's whole value is that "nothing
/// here" and "something here I could not read, and here is why" are different
/// answers on screen.
#[derive(Debug)]
#[cfg(feature = "codec-frame")]
pub enum Carried {
    /// The frame carries no network batch: a handshake message, a keepalive,
    /// or a frame this build's features cannot decode.
    Nothing,
    /// The batch this frame carried, walked best-effort — every record that
    /// decoded, plus where the walk stopped if it did
    /// ([`crate::network_message::parse_frame_payload_best_effort`]).
    Batch(BatchParse),
    /// The session negotiated `Compression` and this BATCH is lz4 that this
    /// reader could not open — the build has no lz4
    /// (`transport-compression`), or the block is malformed. NOT an empty
    /// batch: the bytes were there and are unreadable, which is a different
    /// fact from a frame that carried nothing.
    ///
    /// Carried by ONE record standing for the whole unit, whose
    /// [`PassiveFrame::frame`] is `InboundParseError::CompressionFailed`:
    /// with the batch unopened no message inside it can even be located.
    /// Until that round this was a verdict on one `Frame`'s payload, which is
    /// not where upstream compresses.
    Undecompressible,
    /// A fragment that did not complete a chain, and what the chain router
    /// made of it — including the refusals and aborts, which are exactly the
    /// events a loss-tracking view wants.
    #[cfg(feature = "reassembly")]
    Fragment {
        /// The router's outcome for the fragment's own chain.
        outcome: IngestOutcome,
        /// The other open chain the same fragment ended, as the router named
        /// it ([`crate::reassembly_dispatch::ReassemblyDispatcher::displaced_by_last_ingest`]):
        /// a `First` that restarted its key's chain, or a start that took the
        /// slot of the oldest chain. `None` when it ended no other chain.
        displaced: Option<DisplacedChain>,
    },
    /// A fragment that COMPLETED a chain, and the batch reassembled out of it.
    ///
    /// R2706 — WITH THE BUFFER THE PARSE REFERS TO. [`BatchParse::spans`] is
    /// documented as "(offset, len) within this payload", and for every other
    /// arm that payload is on the wire, so a consumer holding the capture can
    /// go and look. A reassembled payload exists only inside this reader and
    /// was, until this round, dropped the moment the parse came back — so those
    /// spans named a buffer nobody could hold, which is a coordinate with no
    /// referent rather than a coordinate into the capture.
    ///
    /// Carrying it costs no copy: the joiner already owns the bytes as a
    /// `Vec<u8>` and handed them to the parser by reference. It is what lets a
    /// reader dissect a record whose bytes were never contiguous — see
    /// `wz-capture`'s field document, which had no route to one.
    ///
    /// ⚠ These offsets are NOT capture offsets and must never be published as
    /// such. [`PassiveFrame::batch_offset`] stays `None` here for exactly that
    /// reason, and its doc states the rule.
    #[cfg(feature = "reassembly")]
    Reassembled {
        /// The batch parsed out of the joined payload.
        batch: BatchParse,
        /// The joined payload — the buffer `batch.spans` index into.
        joined: alloc::vec::Vec<u8>,
        /// The other open chain the same fragment ended, as on
        /// [`Self::Fragment`]: a `First` with no more to follow restarts its key
        /// and completes on itself.
        displaced: Option<DisplacedChain>,
    },
    /// A fragment that ended its chain because only the session's SN
    /// resolution could have judged the step to it, and this observer never saw
    /// an InitAck: the router's [`AbortReason::Unresolvable`], the fragment that
    /// could not be placed.
    ///
    /// Not a guess with a default mask: a mask that is too wide reads a
    /// wraparound as a gap and one too narrow reads a gap as a wraparound, so
    /// a defaulted verdict would look decisive and be arbitrary. The ordinary
    /// cause is a capture that started mid-session and then lost a fragment, or
    /// crossed the seam of its ring.
    ///
    /// A fragment of a session with no resolution is NOT this by default. Its
    /// chain is followed without the ring — a step of plain `+1` is consecutive
    /// on every ring ([`crate::reassembly_dispatch::SnRing`]) — so the fragments
    /// of such a chain are [`Self::Fragment`] and its close is
    /// [`Self::Reassembled`], as on a session whose ring is known. Only the
    /// fragment that broke the chain is this, and the chain's earlier fragments
    /// keep the outcomes they were given when they arrived.
    #[cfg(feature = "reassembly")]
    FragmentWithoutResolution,
}

#[cfg(feature = "reassembly")]
impl Carried {
    /// The other open chain this message's fragment ended, as the router named
    /// it; `None` for a message that is not a fragment and for a fragment that
    /// ended no other chain.
    pub fn displaced(&self) -> Option<DisplacedChain> {
        match self {
            Self::Fragment { displaced, .. } | Self::Reassembled { displaced, .. } => *displaced,
            Self::Nothing
            | Self::Batch(_)
            | Self::Undecompressible
            | Self::FragmentWithoutResolution => None,
        }
    }
}

/// Why the observer cannot produce the next frame yet, or at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassiveStall {
    /// Not enough buffered bytes for the next prefix + payload. Push more.
    ///
    /// R311y609 — ALSO what a desynchronised direction answers while its
    /// resynchronisation scan has not yet found a boundary it can confirm.
    /// The two are the same fact from the reader's side: more bytes may
    /// change the answer.
    NeedMoreBytes,
    /// The framing is not where this reader thinks it is, announced ONCE at
    /// the offset where the evidence appeared.
    ///
    /// R311y609 — the direction is no longer abandoned. Subsequent calls run
    /// the resynchronisation scan ([`PassiveSession::with_resync_depth`]) and
    /// the frame that resumes carries a [`StreamResync`] saying how much was
    /// skipped. A reader that wants the old terminal behaviour asks for depth
    /// 0.
    Desynchronised {
        /// Offset of the length prefix the evidence appeared at.
        stream_offset: usize,
        /// What the evidence was.
        reason: DesyncReason,
    },
}

/// R311y609 — WHY a direction is judged desynchronised.
///
/// Three arms rather than one, because a reader acts on them differently: an
/// oversize length is a corrupt or mid-frame start, and a run of implausible
/// headers on an otherwise healthy capture is more likely a MID this build's
/// wire-spec vintage does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesyncReason {
    /// A length prefix asked for more than [`MAX_FRAME_PAYLOAD`].
    ///
    /// Reachable ONLY on a lowlatency stream's 4-byte prefix: a `u16` prefix
    /// cannot exceed the cap by construction, which is precisely why this was
    /// never the common case and why [`Self::ImplausibleHeader`] exists.
    OversizeLength {
        /// The length it asked for.
        claimed_len: usize,
    },
    /// The framed body opened with a byte no transport header can be
    /// (`wz_codecs::wire_const::is_credible_transport_header`).
    ///
    /// THE COMMON CASE, and before R311y609 it was invisible: a 2-byte prefix
    /// read at the wrong boundary frames some arbitrary run of payload bytes,
    /// `parse_inbound` answers `Unknown { mid }` for 25 of the 32 MID values,
    /// and the reader walks the rest of the capture at a wrong boundary
    /// reporting confident nonsense. Nothing above could tell.
    ImplausibleHeader {
        /// The byte that cannot be a transport header.
        header: u8,
    },
    /// The length prefix framed an EMPTY body where no sender writes one: at the
    /// first unit of a stream, which is an Init, and on a stream whose batches
    /// carry a `BatchHeader`, where a batch is at least that byte. Anywhere else
    /// an empty body is a batch of no message, which a sender that gave up a
    /// chain of fragments writes, and the reader passes over it.
    EmptyFrame,
    /// R311y610 — the SOURCE of the bytes said it lost some, before this reader
    /// looked at them ([`PassiveSession::note_gap`]).
    ///
    /// The only arm that is not an inference. The three above are this reader
    /// noticing that bytes cannot mean what the framing claims; this one is the
    /// layer below reporting a hole it measured — a forced TCP gap, a capture
    /// that started mid-stream. It matters that they are distinguishable,
    /// because it is the one case where a boundary error is KNOWN rather than
    /// suspected, and the reader must not spend evidence deciding it.
    CaptureGap {
        /// Bytes the source says are absent from the stream at this point.
        /// Zero when the source knows the framing is unknown but not by how
        /// much — a capture that began without a SYN.
        bytes_missing: u64,
    },
}

/// R311y609 — a direction that desynchronised and found its framing again.
///
/// Carried on the FIRST frame decoded after the recovery, because that is the
/// frame whose offset would otherwise be an unexplained jump. A dissector that
/// resumed silently would report a hole as though the wire had none — the same
/// objection [`PassiveSession::observe_at`] answers for expired chains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamResync {
    /// Absolute offset where the direction desynchronised.
    pub desync_offset: usize,
    /// The evidence that desynchronised it.
    pub reason: DesyncReason,
    /// Absolute offset the reader resumed at.
    pub resumed_offset: usize,
    /// Bytes between the two: what this reader will never decode. The number
    /// a loss-accounting view wants, and it is NOT the same as the wire's own
    /// loss — see [`SnAccounting`], which counts what the SENDER numbered.
    pub skipped: usize,
    /// How many chained candidate frames confirmed the resumed boundary.
    ///
    /// Reported rather than assumed, because it IS the confidence: the scan
    /// accepts an offset only when `depth` consecutive frames each carry a
    /// credible header and an in-range length, and a reader weighing an
    /// implausible-looking resync wants to know how much evidence stood
    /// behind it.
    pub confirmed: usize,
}

/// R311y609 — per-direction resynchronisation accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResyncAccounting {
    /// Times this direction desynchronised.
    pub desyncs: u64,
    /// Times it found its framing again.
    pub recoveries: u64,
    /// Total bytes skipped across those recoveries.
    pub skipped_bytes: u64,
}

/// Per-direction stream buffer + cursor.
#[derive(Debug, Default)]
struct DirectionStream {
    buf: Vec<u8>,
    /// Bytes already consumed and drained from `buf`, so `stream_offset`
    /// stays absolute across compactions.
    consumed: usize,
    /// R311y609 — `Some` while this direction is looking for its framing.
    ///
    /// Nothing is consumed while it is set, so `buf[0]` stays the byte at
    /// `consumed` and the scan cursor below is an index into `buf` that
    /// survives across calls.
    desync: Option<DesyncState>,
    /// R311y609 — the recovery to hand to the next frame decoded.
    pending_resync: Option<StreamResync>,
    /// R311y609 — cumulative, for a reader that wants the flow's health
    /// rather than one frame's story.
    accounting: ResyncAccounting,
    /// How the direction's framing was first judged
    /// ([`PassiveSession::first_framing`]): `Some(true)` when a unit was framed
    /// before any desynchronisation this reader inferred, `Some(false)` when
    /// one was inferred first, `None` while neither has happened.
    first_framing: Option<bool>,
    /// The front the reader judged last on a chain unbroken since the
    /// direction's first byte, until it is taken
    /// ([`PassiveSession::take_chain_front`]).
    chain_front: Option<StreamFront>,
    /// Where the last front so judged stood: a unit waiting for its body is
    /// read again from its prefix, and its front is judged once.
    judged_front: Option<usize>,
}

/// R311y609 — the live state of one direction's resynchronisation scan.
#[derive(Debug, Clone, Copy)]
struct DesyncState {
    /// Absolute offset the desynchronisation was judged at.
    ///
    /// The announcing [`PassiveStall::Desynchronised`] is returned by the call
    /// that DETECTS it and by no later one: repeating the stall on every
    /// subsequent call would drown the event that matters in the event that
    /// does not, and a caller that polls would see the same desync a thousand
    /// times.
    at_offset: usize,
    reason: DesyncReason,
    /// Index into `buf` of the lowest candidate offset not yet REFUTED.
    ///
    /// A candidate that failed for lack of bytes is not refuted, and the
    /// cursor does NOT follow past it — it advances only across a contiguous
    /// run of refutations, so no offset is abandoned unexamined.
    scan_cursor: usize,
    /// Buffer length at which the scan can produce a different answer.
    ///
    /// When every offset examined was REFUTED there is no unresolved candidate
    /// to wait on, and the next answer can only come from a longer buffer — so
    /// the threshold becomes one byte past the current length rather than
    /// "never". Getting that arm wrong freezes a scan that is working.
    rescan_at: usize,
}

/// The passive observer for ONE session, both directions.
///
/// Feed it bytes with [`Self::push`] and pull decoded frames with
/// [`Self::next_frame`]. It never blocks, never allocates per frame beyond the
/// decode itself, and holds only the unconsumed tail of each direction.
// No `Debug`: the chain routers hold a staging buffer per slot and
// `ReassemblyDispatcher` deliberately does not derive it either — a debug
// print of an observer mid-reassembly would dump every buffered chain.
pub struct PassiveSession {
    context: FlowContext,
    a: DirectionStream,
    b: DirectionStream,
    /// R311y583 (A2) — one chain router PER DIRECTION.
    ///
    /// A participant keys chains by peer zid because it faces many peers over
    /// one router. An observer faces exactly two half-sessions and may never
    /// learn either zid (a capture that starts mid-session has no Init), so
    /// the direction IS the peer key here and the split is structural rather
    /// than a lookup.
    ///
    /// The chains stage into heap buffers in every build ([`PassiveRouter`]),
    /// so the 64 KiB ceiling costs nothing until fragments actually arrive, and
    /// the two routers themselves are made with the first fragment
    /// ([`PassiveRouters`]): a flow that carries none holds none.
    #[cfg(feature = "reassembly")]
    reasm: PassiveRouters,
    /// R311y585 (A4) — the per-direction `id -> keyexpr` bindings, folded
    /// from every `Declare` this observer decodes.
    ///
    /// Kept HERE rather than left to the consumer for the reason A2 was
    /// written for: a context that is inferred and then unused by its own
    /// crate makes every consumer redo the same work. The Declares arrive
    /// inside the batches `carried` already decodes, so folding them is one
    /// pass over data that has been walked anyway.
    #[cfg(all(feature = "dissect", feature = "codec-declare"))]
    keyexprs: crate::passive_keyexpr::KeyexprTables,
    /// R311y594 — the OBSERVATION instant, in the same milliseconds
    /// [`ReassemblyConfig::reassembly_timeout_ms`] is expressed in.
    ///
    /// An observer's clock is not its own: it is the capture's. A pcap packet
    /// carries the time it was seen and a live tap knows when it arrived, so
    /// the instant is an INPUT rather than something to read off the host —
    /// which also makes a replayed file deterministic, and makes replaying it
    /// at 100x not expire chains that never expired in the original.
    ///
    /// Stays `None` unless a caller advances it ([`Self::observe_at`]), which
    /// is exactly the pre-R311y594 behaviour: a deadline armed at 0 against a
    /// `u64::MAX` window is one nothing can reach.
    ///
    /// R311y615 (§1.1f) — UNGATED, and `Option` rather than `u64`, for two
    /// reasons that only appeared once a consumer wanted the instant for
    /// something other than expiry.
    ///
    /// The gate was wrong because the clock is not a reassembly concept: it is
    /// the capture's, and a build without `reassembly` still reads pcap
    /// timestamps and still wants to know WHEN a frame went past. Expiry was
    /// merely its first consumer.
    ///
    /// The `Option` is what keeps a LATENCY from being fabricated. A `0`
    /// default is indistinguishable from a capture whose first packet is at
    /// epoch, so two frames of an unstamped session would subtract to a
    /// confident `0 ms` round trip. `None` makes "this observer was never told
    /// the time" a fact a consumer has to handle rather than a plausible
    /// measurement it cannot detect.
    ///
    /// Kept in NANOSECONDS, and the millisecond reading every older accessor
    /// returns is this divided by [`NANOS_PER_MILLI`]. One stored value rather
    /// than a pair, so the two readings cannot drift apart.
    observed_at_ns: Option<u64>,
    /// R3054 — the lease each direction's SENDER announced in its own `Open`, in
    /// milliseconds, `None` until that direction's `Open` was read.
    ///
    /// Per direction because the two are different facts: each side states how
    /// long it will tolerate silence from the other, and the lease that judges
    /// whether a direction has gone quiet is the one its sender announced.
    lease_ms: [Option<u64>; 2],
    /// The ring origin each direction's first `Open` announced. See
    /// [`HalfFacts::initial_sn`].
    initial_sn: [Option<u64>; 2],
    /// The wire zid each direction's first `Init` announced, as bytes and
    /// their count: what [`HalfFacts::initial_sn_derivation`] hashes.
    init_zid: [Option<([u8; 16], u8)>; 2],
    /// R3054 — the capture instant of the last message record this direction
    /// produced, `None` while nothing with a clock was read. See
    /// [`HalfFacts::last_seen_ns`]; the millisecond reading is derived from it.
    last_seen_ns: [Option<u64>; 2],
    /// R3054 — whether this direction carried a `Close`.
    close_seen: [bool; 2],
    /// Per direction, what its bytes showed about its `BatchHeader` while no
    /// Init had been seen ([`Self::batch_header_evidence`]). Here and not on
    /// the [`FlowContext`]: the context is what a unit is read in, kept once
    /// per value for every unit ([`crate::passive_messages`]), and these
    /// counts move on every unit that decides.
    batch_header_evidence: [BatchHeaderEvidence; 2],
    /// Per direction, the longest unit and the largest SN read
    /// ([`Self::batch_size_floor`], [`Self::sn_mask_floor`]). On the session
    /// for the reason [`Self::batch_header_evidence`] is.
    unit_extents: [UnitExtents; 2],
    /// R311y609 (C12) — last SN seen per `[direction][conduit]`, where the
    /// conduit index is [`sn_conduit`]. `None` = nothing seen there yet, which
    /// is what makes the first frame a [`SnVerdict::Baseline`] rather than a
    /// gap from zero.
    #[cfg(feature = "codec-frame")]
    sn_last: [[Option<u64>; SN_CONDUITS]; 2],
    /// R311y609 (C12) — cumulative, per direction.
    #[cfg(feature = "codec-frame")]
    sn_accounting: [SnAccounting; 2],
    /// Cumulative, per direction. See [`SnSteps`].
    #[cfg(feature = "codec-frame")]
    sn_steps: [SnSteps; 2],
    /// Per direction, whether [`Self::sn_last`] holds SNs written before the
    /// session had a ring. They are cleared when the ring arrives, so the first
    /// frame judged against the ring is a [`SnVerdict::Baseline`] as it was
    /// before unringed SNs were kept.
    #[cfg(feature = "codec-frame")]
    sn_unringed: [bool; 2],
    /// Per direction, the holes its gaps left that no frame has filled yet
    /// ([`SnVerdict::Reordered`]).
    #[cfg(feature = "codec-frame")]
    sn_holes: [sn_holes::SnHoles; 2],
    /// Per direction, who the sender of its latest JOIN said it was: what
    /// tells a JOIN that starts a sender's SNs from one that only repeats
    /// them ([`Self::start_sns_at_join`]).
    #[cfg(feature = "codec-join")]
    joined: [Option<JoinStatement>; 2],
    /// R311y611 (§1.4b) — messages decoded whose header set a flag bit its own
    /// MID does not define, per direction.
    ///
    /// Reachable only on the datagram path: a stream link's credible-header
    /// gate refuses such a byte and desynchronises instead, and says so. So
    /// this is the counter for the path where nothing else was speaking.
    reserved_headers: [u64; 2],
    /// R311y630 (§14.1) — frames decoded that carry a mandatory extension
    /// their message's space does not define, per direction.
    ///
    /// Reachable on BOTH ingestion paths, unlike `reserved_headers` above: the
    /// credible-header gate judges the transport header byte and has nothing
    /// to say about the extension chain that follows it, so a stream link
    /// decodes such a frame exactly as a datagram link does.
    undefined_mandatory_exts: [u64; 2],
    /// R311y631 (§1.2b) — bytes inside a framing unit that no decoded message
    /// accounts for, per direction.
    ///
    /// Non-zero when the batch walk stopped before the unit was exhausted: a
    /// message that failed to decode, or one whose MID this build does not know
    /// and therefore cannot measure the length of. Both leave a tail whose
    /// contents are unknown, and the walk refuses to guess a boundary inside it.
    ///
    /// This is the counter §1.2b was opened for. Before it, a batch's second
    /// message was not reported ANYWHERE — not as a skipped packet, because the
    /// packet was not skipped, and not as a desynchronisation, because the
    /// framing was never in question. Now the messages are decoded, and what
    /// remains genuinely unreadable is counted here instead of being silent.
    unaccounted_batch_bytes: [u64; 2],
    /// R311y631 (§1.2b) — messages already decoded out of a framing unit and
    /// not yet handed to the caller, per direction.
    ///
    /// [`PassiveSession::next_frame`] yields ONE message per call, which is the
    /// shape every caller loops on. A framing unit yields N, so the surplus
    /// waits here rather than being returned in a `Vec` the caller would have
    /// to remember to drain — a caller that forgot is exactly the silence this
    /// round is closing.
    pending: [alloc::collections::VecDeque<PassiveFrame>; 2],
    /// R311y609 — how many chained candidate frames must agree before the
    /// resynchronisation scan accepts a boundary. `0` disables recovery.
    resync_depth: usize,
}

/// Bit 0 of the `BatchHeader`: the batch behind it is lz4.
///
/// Spelled here as well as in [`crate::compression`], because the observer has
/// to FIND the header in every build and that module exists only with
/// `transport-compression`. The two are held equal below wherever both exist.
pub(crate) const BATCH_HEADER_COMPRESSION: u8 = 0x01;

#[cfg(feature = "transport-compression")]
const _: () = assert!(BATCH_HEADER_COMPRESSION == crate::compression::BATCH_HEADER_COMPRESSION);

/// Whether this build opens lz4 batches. Without `transport-compression` every
/// lz4 batch reads [`Carried::Undecompressible`] whatever its bytes are, so that
/// reading is a statement about the build and not about the bytes, and a reader
/// that weighs units as evidence must not weigh it.
pub const OPENS_LZ4_BATCHES: bool = cfg!(feature = "transport-compression");

/// Whether `unit` reads WHOLE as a run of transport messages, the way
/// [`walk_unit`] decides it for a unit with no header and no lean framing:
/// every message decodes, carries a length and is of this reader's protocol
/// version, a `Frame` reaches as far as [`frame_reach`] says, and the last one
/// ends where the unit ends. No state is read or written, so it can be asked of
/// a unit before the walk reads it.
fn unit_reads_whole(unit: &[u8]) -> bool {
    let mut rest = unit;
    while !rest.is_empty() {
        match parse_inbound_observed(rest) {
            Ok((frame, consumed))
                if consumed > 0
                    && frame
                        .announced_version()
                        .is_none_or(|v| v == wz_codecs::wire_const::PROTOCOL_VERSION) =>
            {
                match frame_reach(&frame, consumed) {
                    // A reach past the unit ends the walk, as the end of it does.
                    Some(reach) => rest = rest.get(reach..).unwrap_or_default(),
                    None => return false,
                }
            }
            _ => return false,
        }
    }
    !unit.is_empty()
}

/// How much of its unit a message that took `consumed` bytes of it reaches,
/// read as upstream's batch reader reads it, or `None` where that reader fails
/// the batch.
///
/// Only a `Frame` differs from `consumed`: it is read as the tail of its unit,
/// so its records end where the batch's next transport message begins
/// ([`end_frame_at_next_message`]), and a record that halts the walk fails the
/// batch ([`BatchParse::fails_the_frames_batch`]). The walk and this probe
/// answer from the same two facts, so a unit cannot read whole in one and not
/// in the other.
fn frame_reach(frame: &InboundFrame, consumed: usize) -> Option<usize> {
    let InboundFrame::Frame { payload, .. } = frame else {
        return Some(consumed);
    };
    let records = parse_frame_payload_best_effort(payload);
    if records.fails_the_frames_batch() {
        return None;
    }
    Some(match records.next_message_at {
        // The records end inside the payload, which the message's bytes hold.
        Some(end) => consumed.saturating_sub(payload.len().saturating_sub(end)),
        None => consumed,
    })
}

/// Whether `unit` reads whole behind a `BatchHeader`: its first byte is the
/// header, and the rest, decompressed where the header says lz4, is a unit
/// [`unit_reads_whole`] accepts. A build that cannot open lz4 answers `false`
/// for a compressed one: it has nothing to read.
fn headed_unit_reads_whole(unit: &[u8]) -> bool {
    match unit.first() {
        Some(h) if h & BATCH_HEADER_COMPRESSION != 0 => {
            decompress_unit(unit).is_some_and(|plain| unit_reads_whole(&plain))
        }
        Some(_) => unit_reads_whole(unit.get(1..).unwrap_or_default()),
        None => false,
    }
}

/// Open one headed batch whose COMPRESSION bit is set: `wire` is
/// the unit, header byte included.
///
/// Through the participant's own [`crate::compression::decompress_batch`], so
/// the observer and the receiver cannot disagree about the format, bounded by
/// [`MAX_FRAME_PAYLOAD`] like every untrusted length this reader acts on.
/// `None` without `transport-compression`: the bytes are lz4 and this build
/// cannot read them, which is the honest answer rather than a batch parsed out
/// of compressed bytes.
fn decompress_unit(wire: &[u8]) -> Option<Vec<u8>> {
    #[cfg(feature = "transport-compression")]
    {
        crate::compression::decompress_batch(wire, MAX_FRAME_PAYLOAD)
    }
    #[cfg(not(feature = "transport-compression"))]
    {
        let _ = wire;
        None
    }
}

#[cfg(feature = "codec-frame")]
mod sn_holes;

/// R311y609 (C12) — SN conduits per direction: one per
/// `(Priority, Reliability)` pair, the same split zenoh mints on.
#[cfg(feature = "codec-frame")]
const SN_CONDUITS: usize = crate::qos::Priority::NUM * 2;

/// R311y609 (C12) — index of one conduit within a direction.
#[cfg(feature = "codec-frame")]
fn sn_conduit(priority: crate::qos::Priority, reliable: bool) -> usize {
    ((priority.wire_byte() as usize) << 1) | usize::from(reliable)
}

/// R311y609 — how many chained candidate frames confirm a resynchronised
/// boundary by default.
///
/// CHOSEN FROM A MEASUREMENT, not from taste, and the estimate it replaced was
/// wrong in the interesting direction.
///
/// A credible transport header is 42 of 256 bytes
/// (`wz_codecs::wire_const::is_credible_transport_header`), which suggests a
/// chain of `d` costs `(42/256)^d` per candidate offset. That model says
/// almost nothing false survives `d = 6`. What
/// `the_resync_scan_lands_on_the_true_boundary_across_noise` actually measures
/// is that a wrong resume needs only ONE lucky hop that lands on the true
/// boundary, after which it inherits the real chain — so wrong resumes are far
/// more common than the model predicts, and also far less harmful.
///
/// The swept numbers at 10 trials per cell, noise runs of 512 / 8192 / 65536
/// bytes in front of 12000 real frames:
///
/// - every depth recovers in every trial, and after the final recovery NO
///   frame is reported off a true boundary (drift 0),
/// - `d = 4` resumes wrongly more often (14 recoveries where 6 and 8 need 10),
/// - `d = 6` and `d = 8` are indistinguishable on every measure,
/// - the worst lead-in — frames reported before the framing rejoins the truth
///   — is 4.
///
/// So 6 is the SMALLEST depth that ties the deepest one swept, and depth costs
/// latency: a direction resumes only once `d` more frames are buffered, and a
/// capture that ends inside the scan never resumes at all. That is the honest
/// failure; the alternative, resuming on thin evidence, reports a wrong
/// boundary as confidently as a right one.
pub const DEFAULT_RESYNC_DEPTH: usize = 6;

/// Hand-written so a debug print never dumps buffered chain bytes: the chain
/// routers hold every fragment staged so far, and a consumer that derives
/// `Debug` over a `PassiveSession` (as `wz_capture::FlowDissection` does)
/// would otherwise print a capture's payloads into its own logs. The
/// occupancy gauge is what a reader actually wants there.
impl core::fmt::Debug for PassiveSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut d = f.debug_struct("PassiveSession");
        d.field("context", &self.context)
            .field("a", &self.a)
            .field("b", &self.b);
        #[cfg(feature = "reassembly")]
        d.field(
            "open_chains",
            &[self.reasm.active_chains(0), self.reasm.active_chains(1)],
        );
        d.finish()
    }
}

// Derivable ONLY in the arm without `reassembly`, where the chain routers
// are absent; with them it initialises each from an explicit config.
#[allow(clippy::derivable_impls)]
impl Default for PassiveSession {
    fn default() -> Self {
        Self {
            context: FlowContext::default(),
            a: DirectionStream::default(),
            b: DirectionStream::default(),
            #[cfg(all(feature = "dissect", feature = "codec-declare"))]
            keyexprs: crate::passive_keyexpr::KeyexprTables::new(),
            // `u64::MAX` keeps the deadline unreachable for a caller that never
            // advances the clock, which is every caller that has one stream of
            // bytes and no time to attach to them. A caller that DOES have
            // timestamps builds with `PassiveSession::with_reassembly_window`
            // instead. Markers start off and are pushed in per frame from the
            // negotiated patch level.
            #[cfg(feature = "reassembly")]
            reasm: PassiveRouters::new(
                ReassemblyConfig::new(PASSIVE_CHAIN_QUOTA, u64::MAX)
                    .with_max_message_bytes(PASSIVE_CHAIN_DEFAULT_BYTES),
            ),
            observed_at_ns: None,
            lease_ms: [None; 2],
            initial_sn: [None; 2],
            init_zid: [None; 2],
            last_seen_ns: [None; 2],
            close_seen: [false; 2],
            batch_header_evidence: [BatchHeaderEvidence::default(); 2],
            unit_extents: [UnitExtents::default(); 2],
            #[cfg(feature = "codec-frame")]
            sn_last: [[None; SN_CONDUITS]; 2],
            #[cfg(feature = "codec-frame")]
            sn_accounting: [SnAccounting::default(); 2],
            #[cfg(feature = "codec-frame")]
            sn_steps: [SnSteps::default(); 2],
            #[cfg(feature = "codec-frame")]
            sn_unringed: [false; 2],
            #[cfg(feature = "codec-frame")]
            sn_holes: [sn_holes::SnHoles::default(); 2],
            #[cfg(feature = "codec-join")]
            joined: [None; 2],
            reserved_headers: [0; 2],
            undefined_mandatory_exts: [0; 2],
            unaccounted_batch_bytes: [0; 2],
            pending: core::array::from_fn(|_| alloc::collections::VecDeque::new()),
            resync_depth: DEFAULT_RESYNC_DEPTH,
        }
    }
}

/// Concurrently-open chains one observed direction may hold. Matches the AP
/// participant's per-peer quota shape; an observer has no way to punish a
/// peer that opens chains it never finishes, so the bound is the defence.
#[cfg(feature = "reassembly")]
const PASSIVE_CHAIN_QUOTA: u16 = 4;

/// Chain slots per direction.
///
/// Not const parameters on [`PassiveSession`]: a struct's const-param DEFAULT
/// does not participate in inference, so `PassiveSession::new()` would fail to
/// resolve at every call site and every consumer would have to spell the two
/// numbers out. The passive path already requires `alloc`, so it is a host
/// shape and a second, constrained instantiation would have no user.
#[cfg(feature = "reassembly")]
pub const PASSIVE_CHAIN_SLOTS: usize = 4;

/// The most bytes one reassembled message may reach, whatever a caller asks:
/// the slot ceiling of [`PassiveRouter`]. It costs nothing until fragments
/// arrive, because the chains are heap buffers that grow with what they stage;
/// what a session actually holds a chain to is its configured figure, which is
/// [`PASSIVE_CHAIN_DEFAULT_BYTES`] unless [`PassiveSession::with_reassembly`]
/// was given another.
#[cfg(feature = "reassembly")]
pub const PASSIVE_CHAIN_CAP: usize = 1 << 30;

/// The bytes one reassembled message may reach in a session built without a
/// figure of its own: the ceiling every passive session held its chains to
/// before a caller could choose one. It still bounds what a corrupt or hostile
/// chain can accumulate.
#[cfg(feature = "reassembly")]
pub const PASSIVE_CHAIN_DEFAULT_BYTES: usize = 65_536;

/// One direction's chain router, staging into heap buffers in EVERY build.
///
/// Not the default arena, [`crate::chain_staging::HeapStaging`], which follows
/// `bounded-heapless` to a fixed array per slot: with the ceiling above that is
/// half a mebibyte of empty slots inside every session, and a debug build ran a
/// test thread's stack out constructing one in the one build that turns the
/// feature on beside this module (`--all-features`). An observer is a host shape
/// (this module requires `alloc`), so the heap trade is the only one it wants.
#[cfg(feature = "reassembly")]
pub type PassiveRouter = ReassemblyDispatcher<
    PASSIVE_CHAIN_SLOTS,
    PASSIVE_CHAIN_CAP,
    crate::chain_staging::VecStaging<PASSIVE_CHAIN_SLOTS, PASSIVE_CHAIN_CAP>,
>;

/// The two directions' chain routers of an observer, made when the first fragment of the flow
/// arrives. A router is a few KiB however few chains it holds (its slots, and the state machine
/// that judges each chain, whose size the runtime's profile decides), and most flows carry no
/// fragment, so an observer of many flows paid that for each of them; the routers of a flow with
/// none are now absent, and a flow's state before its first fragment is what a router with no
/// chain would answer: none open, none to sweep.
#[cfg(feature = "reassembly")]
struct PassiveRouters {
    /// What each router is made with.
    config: ReassemblyConfig,
    /// Direction A's and B's routers, once a fragment arrived.
    made: Option<alloc::boxed::Box<[PassiveRouter; 2]>>,
}

#[cfg(feature = "reassembly")]
impl PassiveRouters {
    /// No routers yet; each is made with `config`.
    fn new(config: ReassemblyConfig) -> Self {
        Self { config, made: None }
    }

    /// The routers, made now when no fragment came before.
    fn make(&mut self) -> &mut [PassiveRouter; 2] {
        let config = self.config;
        self.made.get_or_insert_with(|| {
            alloc::boxed::Box::new(core::array::from_fn(|_| ReassemblyDispatcher::new(config)))
        })
    }

    /// The routers, when a fragment made them.
    fn made_mut(&mut self) -> Option<&mut [PassiveRouter; 2]> {
        self.made.as_deref_mut()
    }

    /// The chains open in direction `seat` (0 for A, 1 for B).
    fn active_chains(&self, seat: usize) -> usize {
        self.made
            .as_deref()
            .map_or(0, |routers| side(routers, seat).active_chains())
    }
}

impl PassiveSession {
    /// A fresh observer with no bytes and no inferred context.
    ///
    /// Its reassembly deadline is unreachable — see
    /// [`Self::with_reassembly_window`] for the caller that has a clock.
    pub fn new() -> Self {
        Self::default()
    }

    /// R311y594 — an observer whose half-finished chains EXPIRE.
    ///
    /// `window_ms` is the per-chain deadline, armed when the chain opens and
    /// enforced by [`Self::observe_at`]. A window is only meaningful to a
    /// caller that also advances the clock; one that does not gets the same
    /// behaviour as [`Self::new`] no matter what it passes here, which is why
    /// the window is a CONSTRUCTOR argument rather than a setter — changing it
    /// mid-flight would re-arm deadlines that are already running and there is
    /// no honest answer to what they should become.
    ///
    /// Without a window the per-direction quota (4) is the whole defence, and
    /// a quota is a bound on CONCURRENCY, not on DURATION: a peer that opens
    /// four chains and abandons them holds those slots for as long as the
    /// reader runs. Bounded for a file that ends; not for a live tap.
    /// R311y609 — how much evidence this observer demands before it resumes a
    /// desynchronised direction. See [`DEFAULT_RESYNC_DEPTH`].
    ///
    /// A BUILDER rather than a constructor, so it composes with
    /// [`Self::with_reassembly_window`], and a setter is honest here where it
    /// was not for the reassembly window: changing the depth mid-flight
    /// affects only scans that have not yet accepted, and there is no armed
    /// state to re-interpret.
    ///
    /// `0` restores the pre-R311y609 behaviour exactly: a desynchronised
    /// direction is abandoned. Kept reachable because it is also the arm that
    /// PROVES the recovery does something — a test that cannot turn a feature
    /// off cannot show it was the feature that acted.
    pub fn with_resync_depth(mut self, depth: usize) -> Self {
        self.resync_depth = depth;
        self
    }

    #[cfg(feature = "reassembly")]
    pub fn with_reassembly_window(window_ms: u64) -> Self {
        Self::with_reassembly(Some(window_ms), PASSIVE_CHAIN_DEFAULT_BYTES)
    }

    /// An observer whose chains expire after `window_ms` (never, for `None`)
    /// and join at most `chain_bytes` into one message, held to
    /// [`PASSIVE_CHAIN_CAP`]. A fragment that would take its chain past it ends
    /// the chain as `CapacityOverflow`, as a smaller figure always did.
    ///
    /// A chain's buffer grows with what it stages, so the figure costs nothing
    /// until a message that large arrives; each direction holds up to four open
    /// chains, so it is also what one hostile peer can make a direction hold
    /// four times over.
    #[cfg(feature = "reassembly")]
    pub fn with_reassembly(window_ms: Option<u64>, chain_bytes: usize) -> Self {
        let config = ReassemblyConfig::new(PASSIVE_CHAIN_QUOTA, window_ms.unwrap_or(u64::MAX))
            .with_max_message_bytes(chain_bytes.min(PASSIVE_CHAIN_CAP));
        Self {
            reasm: PassiveRouters::new(config),
            ..Self::default()
        }
    }

    /// Advance the observation clock to `now_ms` and abort every chain whose
    /// deadline has passed. Returns how many were aborted.
    ///
    /// COUNTED, not silent: an expired chain is data the reader will never see
    /// completed, and a dissection that drops it without saying so reports a
    /// hole as if it were the wire's. The caller decides whether to surface it.
    ///
    /// Monotonicity is the CALLER's to keep — a capture whose packets are out
    /// of order would otherwise walk the clock backwards. Going backwards is
    /// harmless here (nothing expires), which is the right failure for a
    /// timestamp that cannot be trusted.
    ///
    /// R311y615 — UNGATED. Without `reassembly` there is nothing to sweep and
    /// the answer is always `0`, but the clock still advances: the instant is
    /// now carried on every frame ([`PassiveFrame::observed_at_ms`]) and a
    /// consumer measuring latency needs it whether or not this build can
    /// reassemble.
    pub fn observe_at(&mut self, now_ms: u64) -> usize {
        self.observe_at_counting(now_ms).chains
    }

    /// R311y713 (§B7) — the same sweep, reporting the BYTES that went with the
    /// chains as well as their number.
    ///
    /// The staged bytes exist only until the slot is released, so this is the
    /// one instant they can be counted; see
    /// [`crate::reassembly_dispatch::ReassemblyDispatcher::sweep_counting`].
    pub fn observe_at_counting(&mut self, now_ms: u64) -> ChainLoss {
        // The sweep is handed the caller's own millisecond rather than the
        // value read back out of the nanosecond clock: the two are equal for
        // every real instant, and only differ where the multiplication
        // saturates, which is a clock nobody has.
        self.advance_clock(now_ms.saturating_mul(NANOS_PER_MILLI), now_ms)
    }

    /// The same, for a source that knows its instants to the NANOSECOND.
    ///
    /// The clock then keeps all of them, and every frame the observer produces
    /// carries them in [`PassiveFrame::observed_at_ns`]. Reassembly deadlines
    /// are still counted in whole milliseconds, because that is the unit they
    /// are configured in; the sweep is handed this instant rounded down.
    pub fn observe_at_nanos(&mut self, now_ns: u64) -> usize {
        self.observe_at_nanos_counting(now_ns).chains
    }

    /// [`Self::observe_at_nanos`], reporting the bytes that went with the
    /// chains as well as their number, as [`Self::observe_at_counting`] does.
    pub fn observe_at_nanos_counting(&mut self, now_ns: u64) -> ChainLoss {
        self.advance_clock(now_ns, now_ns / NANOS_PER_MILLI)
    }

    /// The one place the observation clock moves. `sweep_ms` is the instant the
    /// reassembly deadlines are judged against.
    fn advance_clock(&mut self, now_ns: u64, sweep_ms: u64) -> ChainLoss {
        self.advance_clock_reporting(now_ns, sweep_ms, |_, _, _| {})
    }

    /// [`Self::advance_clock`], naming each chain the sweep ended by its
    /// direction, channel and priority.
    fn advance_clock_reporting(
        &mut self,
        now_ns: u64,
        sweep_ms: u64,
        ended: impl FnMut(Direction, bool, crate::qos::Priority),
    ) -> ChainLoss {
        self.observed_at_ns = Some(now_ns);
        self.sweep_both(sweep_ms, ended)
    }

    /// Sweep both directions' routers at `sweep_ms`, naming each chain released.
    fn sweep_both(
        &mut self,
        sweep_ms: u64,
        mut ended: impl FnMut(Direction, bool, crate::qos::Priority),
    ) -> ChainLoss {
        #[cfg(feature = "reassembly")]
        {
            let Some(routers) = self.reasm.made_mut() else {
                // No fragment arrived on this flow, so no chain is open to end.
                return ChainLoss::default();
            };
            let [a, b] = routers;
            let mut loss = a.sweep_reporting(sweep_ms, |reliable, priority| {
                ended(Direction::A, reliable, priority)
            });
            loss.absorb(b.sweep_reporting(sweep_ms, |reliable, priority| {
                ended(Direction::B, reliable, priority)
            }));
            loss
        }
        #[cfg(not(feature = "reassembly"))]
        {
            let _ = (sweep_ms, &mut ended);
            ChainLoss::default()
        }
    }

    /// [`Self::observe_at_nanos_counting`], naming each chain the deadline sweep
    /// ended by its direction, channel and priority: what a driver that hands
    /// out chain identities needs to end the right one.
    pub fn observe_at_nanos_reporting(
        &mut self,
        now_ns: u64,
        ended: impl FnMut(Direction, bool, crate::qos::Priority),
    ) -> ChainLoss {
        self.advance_clock_reporting(now_ns, now_ns / NANOS_PER_MILLI, ended)
    }

    /// [`Self::abandon_open_chains_counting`], naming each chain abandoned, as
    /// [`Self::observe_at_nanos_reporting`] does.
    pub fn abandon_open_chains_reporting(
        &mut self,
        ended: impl FnMut(Direction, bool, crate::qos::Priority),
    ) -> ChainLoss {
        // `u64::MAX` expires every open slot: see `abandon_open_chains_counting`.
        self.sweep_both(u64::MAX, ended)
    }

    /// R311y655 — abandon every chain still open, WHATEVER its deadline says.
    ///
    /// The deadline sweep in [`Self::observe_at`] answers "has this chain waited
    /// too long"; this answers a question the observer cannot ask itself at all:
    /// "is anything more coming". Only the caller knows that a capture ended, a
    /// file ran out, or a link closed — the same argument R311y609's
    /// `force_oldest_gap` was written for, one layer up, and the reason it is a
    /// separate verb rather than a destructor: calling it on a live tap would
    /// abandon a chain that was still going to complete.
    ///
    /// UNGATED, like [`Self::observe_at`] beside it and for the same reason: a
    /// build without `reassembly` holds no chains, so `0` is the true answer and
    /// a caller must not have to know which features this binary carries.
    ///
    /// Does NOT touch the observation clock. `observe_at(u64::MAX)` would sweep
    /// the same slots and would leave every later frame stamped at the end of
    /// time.
    pub fn abandon_open_chains(&mut self) -> usize {
        self.abandon_open_chains_counting().chains
    }

    /// R311y713 (§B7) — the same, reporting the bytes the abandoned chains had
    /// already gathered.
    pub fn abandon_open_chains_counting(&mut self) -> ChainLoss {
        // `u64::MAX` is what makes the deadline unreachable-in-reverse: a slot
        // is kept when `now < deadline`, so the largest instant there is
        // expires every open slot including the ones built with no window at
        // all, whose deadline is that same value.
        self.sweep_both(u64::MAX, |_, _, _| {})
    }

    /// The observation instant last handed to [`Self::observe_at`], or `0` if
    /// none ever was.
    ///
    /// Kept for the reassembly-deadline reading it was written for, where `0`
    /// IS the pre-clock value. A consumer that must tell "never told" from
    /// "told, at zero" reads [`Self::observed_at`] instead.
    pub fn now_ms(&self) -> u64 {
        self.observed_at().unwrap_or(0)
    }

    /// R311y615 (§1.1f) — the observation instant in milliseconds, or `None`
    /// when this observer was never given one.
    pub fn observed_at(&self) -> Option<u64> {
        self.observed_at_ns.map(|ns| ns / NANOS_PER_MILLI)
    }

    /// The observation instant to the nanosecond, or `None` when this observer
    /// was never given one. [`Self::observed_at`] is this divided down.
    pub fn observed_at_nanos(&self) -> Option<u64> {
        self.observed_at_ns
    }

    /// The current inferred context. Read it BESIDE a frame rather than after
    /// a batch: [`PassiveFrame::context`] carries the value as of that frame,
    /// and this one moves.
    pub fn context(&self) -> FlowContext {
        self.context
    }

    /// Append raw stream bytes for one direction, in order. The caller (G1's
    /// capture layer, or a test) owns ordering and de-duplication; this is a
    /// byte sink, not a TCP reassembler.
    pub fn push(&mut self, direction: Direction, bytes: &[u8]) {
        self.stream_mut(direction).buf.extend_from_slice(bytes);
    }

    /// R311y610 — the byte source declares a DISCONTINUITY at the current write
    /// point: everything pushed after this call belongs to a different, unknown
    /// framing offset than everything pushed before it.
    ///
    /// Call it BEFORE pushing the bytes on the far side of the hole, and after
    /// draining what the near side yielded — anything still buffered is on the
    /// wrong side of a boundary this reader can no longer place, and the scan
    /// will step over it and count it in [`StreamResync::skipped`]. Returns
    /// `true` when this call is what desynchronised the direction, `false` when
    /// it was already looking for its framing (a second hole inside a scan
    /// changes nothing — the scan is already running and its `desync_offset`
    /// must keep naming the FIRST loss).
    ///
    /// # Why the source has to say so, and R311y609 could not
    ///
    /// R311y609 gave the reader a detector — a length prefix and the header
    /// byte behind it — and measured what it costs to rely on it: 45-68% of the
    /// frames after a hole, AT EVERY SCAN DEPTH, because the loss happens
    /// before the scan starts. A 2-byte prefix read off spliced bytes claims up
    /// to [`MAX_FRAME_PAYLOAD`], 42 of 256 byte values pass as a credible
    /// header, and when both happen the reader consumes that many REAL bytes as
    /// one body and never suspects a thing. No deeper scan helps, because
    /// nothing has told the scan to run.
    ///
    /// The evidence that settles it is not on the wire at all — it is the fact
    /// that the layer below LOST bytes, which that layer measured and this one
    /// cannot see. So it is handed across rather than inferred, and the reader
    /// then spends its depth-`N` corroboration on finding the boundary instead
    /// of on discovering that it needs to.
    pub fn note_gap(&mut self, direction: Direction, bytes_missing: u64) -> bool {
        let stream = self.stream_mut(direction);
        let fresh = stream.desync.is_none();
        let _ = stream.desynchronise(DesyncReason::CaptureGap { bytes_missing });
        fresh
    }

    /// Decode the next complete frame in `direction`, or say why not.
    ///
    /// Each call re-reads [`FlowContext::prefix_width`], so a session that
    /// reframes to the 4-byte prefix at Established is followed across the
    /// boundary without the caller doing anything.
    ///
    /// R311y631 (§1.2b) — ONE framing unit can hold several messages, so a
    /// call that reads an envelope decodes all of them and returns the first;
    /// the rest are handed out by the following calls, before any new bytes are
    /// read. Every caller already loops until [`PassiveStall`], so this widens
    /// what those loops see without any of them changing.
    pub fn next_frame(&mut self, direction: Direction) -> Result<PassiveFrame, PassiveStall> {
        self.next_frame_with(direction, &|_| None)
    }

    /// [`Self::next_frame`], with the instants of the bytes supplied by the
    /// source that holds them.
    ///
    /// `instant_of` answers, for an offset in this direction's stream (the
    /// coordinate [`PassiveFrame::stream_offset`] is written in), the capture
    /// instant in nanoseconds of the packet that carried the byte there, or
    /// `None` when the source cannot say. Each frame is stamped with the answer
    /// for ITS FIRST BYTE -- the byte its row names, `stream_offset +
    /// prefix_width + unit_offset` (see [`PassiveFrame::observed_at_ns`]); where
    /// there is none, with the observer's own clock, which is what plain
    /// `next_frame` has always done.
    ///
    /// # Why the observer cannot work it out for itself
    ///
    /// It is handed bytes, not packets. The clock it holds is the instant of the
    /// LAST packet pushed, and a byte stream decodes later than it arrives
    /// whenever a segment waits behind a hole or for a late neighbour: stamped
    /// with that clock, a record read at the end of the capture reports the end
    /// of the capture, however early its packet was. The source is the layer
    /// that knows which packet carried which byte, so it says.
    pub fn next_frame_with(
        &mut self,
        direction: Direction,
        instant_of: &dyn Fn(usize) -> Option<u64>,
    ) -> Result<PassiveFrame, PassiveStall> {
        let seat = usize::from(direction == Direction::B);
        if let Some(frame) = side_mut(&mut self.pending, seat).pop_front() {
            return Ok(frame);
        }
        let mut walked = self.read_unit(direction, instant_of)?.frames.into_iter();
        let first = walked.next().ok_or(PassiveStall::NeedMoreBytes)?;
        side_mut(&mut self.pending, seat).extend(walked);
        Ok(first)
    }

    /// [`Self::next_frame_with`], a whole framing unit at a time, with the
    /// context the unit was read in.
    ///
    /// What a holder needs that keeps a unit's records as index entries and reads
    /// them again later ([`redecode_unit`]): the records come out together, so
    /// the holder can keep them side by side, and [`ReadUnit::start`] is the
    /// context in force before the first of them was folded, which no record
    /// carries (each carries the context AFTER itself).
    ///
    /// Records [`Self::next_frame_with`] queued and has not handed out yet come
    /// first, as a unit of their own whose start is `None`: they are the rest of
    /// a unit whose front was handed out one record at a time, so no start can
    /// be stated for them alone. A reader that uses only this door never sees
    /// one.
    pub fn next_unit_with(
        &mut self,
        direction: Direction,
        instant_of: &dyn Fn(usize) -> Option<u64>,
    ) -> Result<ReadUnit, PassiveStall> {
        let seat = usize::from(direction == Direction::B);
        if !side(&self.pending, seat).is_empty() {
            return Ok(ReadUnit {
                start: None,
                frames: side_mut(&mut self.pending, seat).drain(..).collect(),
            });
        }
        self.read_unit(direction, instant_of)
    }

    /// Read the next framing unit of `direction`'s stream that carries a
    /// record, every record of it.
    ///
    /// The body of [`Self::next_frame_with`] and [`Self::next_unit_with`]. The
    /// unit handed back is never empty: a batch of no message is passed over,
    /// and what follows it is read in the same call, since a caller that drains
    /// a direction stops at [`PassiveStall::NeedMoreBytes`] and may have no more
    /// bytes to hand it.
    fn read_unit(
        &mut self,
        direction: Direction,
        instant_of: &dyn Fn(usize) -> Option<u64>,
    ) -> Result<ReadUnit, PassiveStall> {
        loop {
            if let Some(unit) = self.read_batch(direction, instant_of)? {
                return Ok(unit);
            }
        }
    }

    /// Take one batch off `direction`'s stream (resynchronising first where the
    /// direction lost its framing) and walk it: `None` for a batch of no message,
    /// whose bytes are consumed.
    ///
    /// A sender writes such a batch: the stop fragment zenoh ends a given-up chain
    /// with encodes to nothing, and its batch leaves all the same
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `fragment.ext_drop = Some(fragment::ext::Drop::new());`).
    /// Its receivers read no message there (`io/zenoh-transport/src/unicast/universal/rx.rs` @
    /// `while !batch.is_empty() {`).
    fn read_batch(
        &mut self,
        direction: Direction,
        instant_of: &dyn Fn(usize) -> Option<u64>,
    ) -> Result<Option<ReadUnit>, PassiveStall> {
        let width = self.context.prefix_width(direction);
        // R2803 — WHICH MESSAGE SET may begin here. Read beside `width` and for
        // the same reason: both are facts about the LINK, and the borrow below
        // is of one direction's buffer.
        let lean = self.context.lowlatency_active(direction);
        // And whether the unit opens with a batch header rather
        // than with a message.
        let mut headed = self.context.batch_header_active(direction);
        let depth = self.resync_depth;

        // R311y609 — a desynchronised direction is no longer terminal: the
        // detecting call announced it, and every later one scans. Where no
        // Init was seen the scan may find the stream headed or not, and the
        // reading its chain confirmed is the direction's from then on.
        if self.stream(direction).desync.is_some() {
            let may_infer = self.context.holds_no_init();
            let modes: &[bool] = match (may_infer, headed) {
                (true, true) => &[true, false],
                (true, false) => &[false, true],
                (false, h) => {
                    if h {
                        &[true]
                    } else {
                        &[false]
                    }
                }
            };
            match self.stream_mut(direction).try_resync(width, depth, modes) {
                Some((resync, resumed_headed)) => {
                    self.stream_mut(direction).pending_resync = Some(resync);
                    if may_infer {
                        self.context
                            .set_batch_header_inferred(direction, resumed_headed);
                        let seen = side_mut(
                            &mut self.batch_header_evidence,
                            usize::from(direction == Direction::B),
                        );
                        if resumed_headed {
                            seen.headed_resyncs = seen.headed_resyncs.saturating_add(1);
                        } else {
                            seen.plain_resyncs = seen.plain_resyncs.saturating_add(1);
                        }
                        headed = resumed_headed;
                    }
                }
                None => return Err(PassiveStall::NeedMoreBytes),
            }
        }
        let stream = self.stream_mut(direction);

        if stream.buf.len() < width {
            return Err(PassiveStall::NeedMoreBytes);
        }
        let payload_len = read_prefix(&stream.buf, 0, width);
        let stream_offset = stream.consumed;
        if payload_len > MAX_FRAME_PAYLOAD {
            return Err(stream.desynchronise(DesyncReason::OversizeLength {
                claimed_len: payload_len,
            }));
        }
        if payload_len == 0 {
            // Nothing consumed yet: the first unit, no boundary before it.
            if headed || stream.consumed == 0 {
                return Err(stream.desynchronise(DesyncReason::EmptyFrame));
            }
            stream.buf.drain(..width);
            stream.consumed = stream.consumed.saturating_add(width);
            return Ok(None);
        }
        // The header byte decides the boundary, and it arrives long before the
        // rest of the body — so it is judged HERE rather than after the wait.
        // A wrong 2-byte prefix routinely frames tens of kilobytes; waiting for
        // them before noticing would hand the scan a starting point that is
        // already past the boundary it is looking for.
        let Some(&header) = stream.buf.get(width) else {
            return Err(PassiveStall::NeedMoreBytes);
        };
        // A front on a chain that has not broken since the direction's first
        // byte stands where its sender wrote a batch's first byte, whatever the
        // byte says: kept for the source, which knows whether that first byte
        // is the stream's and how far the bytes are vouched for.
        let front_at = stream_offset.saturating_add(width);
        if stream.accounting.desyncs == 0 && stream.judged_front != Some(front_at) {
            stream.judged_front = Some(front_at);
            stream.chain_front = Some(StreamFront {
                offset: front_at,
                byte: header,
            });
        }
        // R2803 — a lean link carries `Close | KeepAlive | Network(..)`, so the
        // transport-only question refuses every data frame on one. Measured: a
        // real capture desynchronised on its first Declare (`header 0x9e`) and
        // abandoned 20 KiB behind it, with the handshake before it read clean.
        // On a headed unit the first byte is the BatchHeader, whose
        // one defined bit is compression; a byte with any other bit set is not
        // a boundary this sender could have written. What follows a set bit is
        // lz4 and has no header to judge.
        let credible = if headed {
            header & !BATCH_HEADER_COMPRESSION == 0
        } else if lean {
            wz_codecs::wire_const::is_credible_lowlatency_header(header)
        } else {
            wz_codecs::wire_const::is_credible_transport_header(header)
        };
        if !credible {
            return Err(stream.desynchronise(DesyncReason::ImplausibleHeader { header }));
        }
        // At most the prefix and `MAX_FRAME_PAYLOAD`, checked above.
        let unit_end = width.saturating_add(payload_len);
        let Some(body) = stream.buf.get(width..unit_end).map(<[u8]>::to_vec) else {
            return Err(PassiveStall::NeedMoreBytes);
        };
        stream.buf.drain(..unit_end);
        stream.give_back_capacity();
        stream.consumed = stream.consumed.saturating_add(unit_end);
        if stream.first_framing.is_none() {
            stream.first_framing = Some(true);
        }
        let resync = stream.pending_resync.take();
        // A message's instant is that of ITS first byte, which the walk names as
        // an offset from the unit's first byte (the length prefix, at
        // `stream_offset`). The observer's own clock stands in only where the
        // source could not say.
        let clock = self.observed_at_ns;
        let at = |from_unit_start: usize| {
            instant_of(stream_offset.saturating_add(from_unit_start)).or(clock)
        };

        // A byte STREAM is a unicast link by construction — zenoh has no
        // multicast stream transport — so `inadmissible_on_link` cannot arise
        // here, which is what `LinkHandshake::Present` says.
        let start = self.context;
        let frames = self.decode_framing_unit(
            direction,
            &body,
            UnitSource {
                // The one caller that counts BYTES: `stream.consumed` is
                // where this unit's length prefix stood in the direction's
                // stream.
                anchor: Anchor::bytes(stream_offset),
                prefix_width: width,
                instant_of: &at,
            },
            LinkHandshake::Present,
            resync,
        );
        // A batch header alone. A recovery it was read after is told by the next
        // record.
        if frames.is_empty() {
            self.stream_mut(direction).pending_resync = resync;
            return Ok(None);
        }
        Ok(Some(ReadUnit {
            start: Some(start),
            frames,
        }))
    }

    /// R311y631 (§1.2b) — decode EVERY transport message in one framing unit.
    ///
    /// # Why a unit is not a message
    ///
    /// It was read as one until this round, on both ingestion paths, and the
    /// claim that justified it — "zenoh puts exactly one wire message in each
    /// datagram" — cited this workspace's own sender rather than either
    /// reference implementation. Both of those batch. zenoh loops
    /// `while !batch.is_empty()` over a received unit on the datagram path
    /// (`zenoh-transport-1.5.0/src/multicast/rx.rs:287`) and on the stream path
    /// (`.../unicast/universal/rx.rs:220`); pico does not even re-read the link
    /// while its buffer still holds bytes, decoding the next message straight
    /// out of the residue (`vendor/zenoh-pico/src/transport/multicast/rx.c:68-77`)
    /// after advancing by exactly one message's length (`:99`). Batching is on
    /// by default in zenoh's transmission pipeline, so this is the ordinary
    /// case and not a corner of the protocol.
    ///
    /// A `Fragment` consumes the remainder of its unit. A `Frame` ends where its
    /// records do: upstream's reader stops at the first message that does not
    /// decode as a network one and the batch's loop reads it as the next
    /// transport message (`commons/zenoh-codec/src/transport/frame.rs` @
    /// `reader.rewind(mark);`), so a batch may hold `[Frame][KeepAlive]` and
    /// `[Frame][Frame]` as well as `[KeepAlive][Frame]`; the walk cuts a
    /// `Frame` at the message behind it ([`BatchParse::next_message_at`]).
    ///
    /// # What is per-unit and what is per-message
    ///
    /// The negotiated batch ceiling and the resynchronisation record belong to
    /// the UNIT: the InitAck agreed a size for the whole batch, and a recovery
    /// happened once, at its boundary. So `exceeds_negotiated_batch` is
    /// computed on the unit and carried by every message in it, and `resync` is
    /// attached to the first message only. Everything else — the fold, the SN
    /// verdict, the carried payload, the reserved header bits, the mandatory
    /// extension check — is a property of one message and is computed per
    /// message.
    ///
    /// R2206 (open-debt item 561) — the anchor arrives as an [`Anchor`], which
    /// is a coordinate AND the space it is in, because a caller that could hand
    /// in the number alone is what item 561 was.
    ///
    /// Inferring the space from `prefix_width == 0` would work today and is a
    /// guess: the width is a fact about FRAMING and the space is a fact about
    /// what the caller counted, and the two agree only for as long as no link
    /// arrives that frames without a prefix over a stream. A caller that knows
    /// which number it handed in is the only party that does.
    ///
    /// `source.instant_of` is how the walk learns when a message was captured:
    /// it is asked, for a byte, how far that byte stands from the unit's FIRST
    /// byte, and answers the capture instant in nanoseconds of the packet that
    /// carried it. Each message is stamped with the answer for ITS first byte
    /// ([`PassiveFrame::observed_at_ns`]). The caller supplies it, because only
    /// the caller knows which packet a byte came from; where it knows nothing it
    /// answers with the observer's own clock.
    ///
    /// Every message of the unit is stamped with
    /// [`PassiveFrame::unit_read_whole`] here and not as it is decoded, because
    /// whether the unit was read whole is known only once its walk has ended.
    ///
    /// The walk itself is [`walk_unit`], shared with [`redecode_unit`]: this
    /// session is the [`UnitJudge`] that answers what one unit's bytes cannot.
    fn decode_framing_unit(
        &mut self,
        direction: Direction,
        bytes: &[u8],
        source: UnitSource<'_>,
        handshake: LinkHandshake,
        resync: Option<StreamResync>,
    ) -> Vec<PassiveFrame> {
        let UnitSource {
            anchor,
            prefix_width,
            instant_of,
        } = source;
        walk_unit(
            &mut LiveJudge {
                session: self,
                instant_of,
            },
            UnitInput {
                direction,
                bytes,
                anchor,
                prefix_width,
                handshake,
                opened: None,
            },
            resync,
            0,
        )
    }

    /// Record that `seat`'s direction produced a record captured at `instant`.
    ///
    /// Keeps the LATEST instant: one direction's records come out in stream
    /// order, and a segment captured out of order can put an earlier packet
    /// behind a later one, which must not make the direction look to have
    /// fallen silent. `None` leaves what is held, since an observer that has a
    /// clock never loses it and a clockless record has no earlier reading to
    /// erase.
    fn note_last_seen(&mut self, seat: usize, instant: Option<u64>) {
        let seen = side_mut(&mut self.last_seen_ns, seat);
        *seen = match (*seen, instant) {
            (Some(held), Some(this)) => Some(held.max(this)),
            (held, this) => this.or(held),
        };
    }

    /// What `direction`'s bytes showed about its `BatchHeader` while no Init
    /// had been seen: the grounds of an inferred reading. Nothing counts once
    /// an Init is seen, so a capture that holds the handshake counts at most
    /// the units read before it, the one carrying the first Init included,
    /// and its reading is the handshake's (`stated`), not these counts'.
    pub fn batch_header_evidence(&self, direction: Direction) -> BatchHeaderEvidence {
        *side(
            &self.batch_header_evidence,
            usize::from(direction == Direction::B),
        )
    }

    /// What `direction`'s units showed of the batch size and the SN ring.
    pub fn unit_extents(&self, direction: Direction) -> UnitExtents {
        *side(&self.unit_extents, usize::from(direction == Direction::B))
    }

    /// The negotiated batch size, with the floor the units put under it: the
    /// longest unit either direction sent.
    pub fn batch_size_floor(&self) -> FloorReading {
        let longest = self.unit_extents.iter().map(|e| e.longest_unit).max();
        FloorReading::of(
            self.context.batch_size().map(u64::from),
            longest.filter(|&n| n > 0),
        )
    }

    /// The SN ring mask, with the floor the sequence numbers put under it: the
    /// narrowest ring a session can negotiate that holds the largest SN either
    /// direction sent ([`crate::sn::wire::narrowest_mask_covering`]). The narrowest
    /// ring of all is no floor, since every session holds at least that.
    pub fn sn_mask_floor(&self) -> FloorReading {
        let narrowest = crate::sn::wire::mask_from_res(0);
        let largest = self.unit_extents.iter().filter_map(|e| e.largest_sn).max();
        FloorReading::of(
            self.context.sn_mask(),
            largest
                .map(crate::sn::wire::narrowest_mask_covering)
                .filter(|&mask| mask > narrowest),
        )
    }

    /// Whether the session negotiated compression, and on what grounds:
    /// [`FlowContext::compression_reading`] over this session's context and
    /// both directions' [`Self::batch_header_evidence`].
    pub fn compression_reading(&self) -> Reading<bool> {
        self.context.compression_reading(
            [Direction::A, Direction::B].map(|d| self.batch_header_evidence(d)),
        )
    }

    /// R311y631 (§1.2b) — bytes of a framing unit no decoded message accounts
    /// for, cumulative, in `direction`.
    ///
    /// See `PassiveSession::decode_framing_unit` for when it moves. Zero is
    /// the ordinary reading: every message of every batch was decoded and its
    /// length was known.
    pub fn unaccounted_batch_bytes(&self, direction: Direction) -> u64 {
        *side(
            &self.unaccounted_batch_bytes,
            usize::from(direction == Direction::B),
        )
    }

    /// R311y609 (C12) — the SN accounting for one direction so far.
    #[cfg(feature = "codec-frame")]
    pub fn sn_accounting(&self, direction: Direction) -> SnAccounting {
        *side(&self.sn_accounting, usize::from(direction == Direction::B))
    }

    /// The SN steps for one direction so far. See [`SnSteps`].
    #[cfg(feature = "codec-frame")]
    pub fn sn_steps(&self, direction: Direction) -> SnSteps {
        *side(&self.sn_steps, usize::from(direction == Direction::B))
    }

    /// Whether `direction` is looking for its framing now: it lost it, and no
    /// boundary has been confirmed since.
    pub fn is_desynchronised(&self, direction: Direction) -> bool {
        self.stream(direction).desync.is_some()
    }

    /// R311y609 — the resynchronisation accounting for one direction so far.
    /// Always zero on a datagram link, which has no framing to lose.
    pub fn resync_accounting(&self, direction: Direction) -> ResyncAccounting {
        self.stream(direction).accounting
    }

    /// How `direction`'s stream framing was FIRST judged: `Some(true)` when
    /// the reader framed a unit before it inferred any desynchronisation,
    /// `Some(false)` when it inferred one first, `None` while neither has
    /// happened, and always on a datagram link, which has no framing to lose.
    /// A hole the source reported ([`DesyncReason::CaptureGap`]) judges
    /// nothing. Once judged it stays: a stream joined mid-unit that finds its
    /// framing again is still one that lost it first.
    pub fn first_framing(&self, direction: Direction) -> Option<bool> {
        self.stream(direction).first_framing
    }

    /// The front of the unit the last read of `direction` judged, taken: the
    /// first byte past a length prefix, on a chain of units that has not lost
    /// its framing since the first byte this direction was handed. `None`
    /// when that read judged no new front, and on every read after the
    /// direction's first desynchronisation, a hole the source reported
    /// included: a front a scan found was chosen for looking like one.
    ///
    /// The front is judged before its unit's body arrives, so a front that
    /// ends the chain (its byte is not one this link may begin a unit with) is
    /// handed out as well as one whose unit was read. One slot, overwritten by
    /// the next read that judges a front: a source that weighs fronts takes it
    /// after every read.
    pub fn take_chain_front(&mut self, direction: Direction) -> Option<StreamFront> {
        self.stream_mut(direction).chain_front.take()
    }

    /// R3054 — what is known of one direction's half of the session. See
    /// [`HalfFacts`].
    pub fn half(&self, direction: Direction) -> HalfFacts {
        let seat = usize::from(direction == Direction::B);
        HalfFacts {
            lease_ms: *side(&self.lease_ms, seat),
            last_seen_ms: side(&self.last_seen_ns, seat).map(|ns| ns / NANOS_PER_MILLI),
            last_seen_ns: *side(&self.last_seen_ns, seat),
            close_seen: *side(&self.close_seen, seat),
            initial_sn: *side(&self.initial_sn, seat),
            initial_sn_derivation: self.initial_sn_derivation(seat, direction),
        }
    }

    /// [`HalfFacts::initial_sn_derivation`] for the direction at `seat`.
    fn initial_sn_derivation(
        &self,
        seat: usize,
        direction: Direction,
    ) -> Option<InitialSnDerivation> {
        let announced = (*side(&self.initial_sn, seat))?;
        let (sender, sender_len) = (*side(&self.init_zid, seat))?;
        let (receiver, receiver_len) = (*side(&self.init_zid, usize::from(seat == 0)))?;
        let mask = self.context.sn_mask_of(direction)?;
        let derived = crate::initial_sn::zenoh_initial_sn(
            sender.get(..usize::from(sender_len)).unwrap_or_default(),
            receiver
                .get(..usize::from(receiver_len))
                .unwrap_or_default(),
            mask,
        );
        Some(if derived == announced {
            InitialSnDerivation::Derived
        } else {
            InitialSnDerivation::NotDerived
        })
    }

    /// R311y611 (§1.4b) — messages this direction decoded whose header set a
    /// bit its MID does not define. See [`PassiveFrame::reserved_header_bits`].
    pub fn reserved_headers(&self, direction: Direction) -> u64 {
        *side(
            &self.reserved_headers,
            usize::from(direction == Direction::B),
        )
    }

    /// R311y630 (§14.1) — frames this direction decoded that carry a mandatory
    /// extension their message's space does not define. See
    /// [`PassiveFrame::undefined_mandatory_ext`].
    pub fn undefined_mandatory_exts(&self, direction: Direction) -> u64 {
        *side(
            &self.undefined_mandatory_exts,
            usize::from(direction == Direction::B),
        )
    }

    /// R311y610 — bytes pushed into this direction and not yet consumed.
    ///
    /// The one accumulation this type owns, and therefore the one a live tap
    /// has to be able to watch: a direction looking for its framing consumes
    /// NOTHING while it scans, so [`RESYNC_SCAN_WINDOW`] is what keeps that
    /// from being unbounded. A number that can only be inferred from the
    /// caller's own bookkeeping is a bound nobody can check.
    pub fn buffered(&self, direction: Direction) -> usize {
        self.stream(direction).buf.len()
    }

    /// Bytes the two directions' stream buffers hold allocated, consumed or not:
    /// what a handle that keeps this observer holds for it, which
    /// [`Self::buffered`] (the bytes waiting) does not say.
    pub fn buffer_capacity(&self) -> usize {
        self.a.buf.capacity().saturating_add(self.b.buf.capacity())
    }

    /// R311y609 (C12) — judge one decoded frame's sequence number against the
    /// last one seen on its conduit, and fold the verdict into the direction's
    /// accounting.
    ///
    /// Returns `None` for every message that carries no SN, which is what
    /// keeps a keepalive-only stretch of a capture from looking like a gap.
    #[cfg(feature = "codec-frame")]
    fn track_sn(
        &mut self,
        direction: Direction,
        frame: &Result<InboundFrame, InboundParseError>,
    ) -> Option<SnVerdict> {
        let (sn, reliable, priority) = match frame {
            Ok(InboundFrame::Frame {
                sn,
                reliable,
                priority,
                ..
            }) => (*sn, *reliable, *priority),
            #[cfg(feature = "reassembly")]
            Ok(InboundFrame::Fragment {
                sn,
                reliable,
                priority,
                ..
            }) => (*sn, *reliable, *priority),
            _ => return None,
        };
        let idx = usize::from(direction == Direction::B);
        // Every count below is of frames seen, far from wrapping: they saturate.
        let acc = side_mut(&mut self.sn_accounting, idx);
        acc.frames = acc.frames.saturating_add(1);
        // A priority's wire byte is below `Priority::NUM`, so every conduit is a slot.
        let conduit = sn_conduit(priority, reliable);
        let steps = side_mut(&mut self.sn_steps, idx);
        let Some(mask) = self.context.sn_mask_of(direction) else {
            acc.without_resolution = acc.without_resolution.saturating_add(1);
            // No ring, so no verdict; the step to the next integer is still a
            // fact (see `SnSteps`). A repeated SN leaves the slot as it is.
            if let Some(slot) = side_mut(&mut self.sn_last, idx).get_mut(conduit) {
                if let Some(last) = *slot {
                    if sn == last.wrapping_add(1) {
                        steps.follows = steps.follows.saturating_add(1);
                    } else {
                        steps.breaks = steps.breaks.saturating_add(1);
                    }
                }
                *slot = Some(sn);
            }
            *side_mut(&mut self.sn_unringed, idx) = true;
            return Some(SnVerdict::WithoutResolution);
        };
        let holes = side_mut(&mut self.sn_holes, idx);
        if core::mem::take(side_mut(&mut self.sn_unringed, idx)) {
            *side_mut(&mut self.sn_last, idx) = [None; SN_CONDUITS];
            holes.retire(acc);
        }
        holes.ring(mask, acc);
        let slot = side_mut(&mut self.sn_last, idx).get_mut(conduit)?;
        let verdict = match *slot {
            None => SnVerdict::Baseline,
            Some(last) if (sn & mask) == (last & mask) => SnVerdict::Duplicate,
            // Behind the last frame: a hole's SN, or stale.
            Some(last) if !crate::sn::wire::precedes(mask, last, sn) => {
                match holes.fill(conduit, sn, mask, acc) {
                    Some(fill) => SnVerdict::Reordered {
                        hole: fill.hole,
                        sn: sn & mask,
                        remaining: fill.remaining,
                    },
                    None => SnVerdict::OutOfWindow,
                }
            }
            Some(last) => {
                // `precedes` held, so the modular distance is in `1..=half`.
                let step = sn.wrapping_sub(last) & mask;
                // The holes this conduit still has move one step further behind.
                holes.age(conduit, sn & mask, mask, acc);
                if step == 1 {
                    SnVerdict::Continuous
                } else {
                    // `step` is 2 or more here, so the hole is not empty.
                    let missing = step.saturating_sub(1);
                    let hole = acc.gaps.saturating_add(1);
                    holes.open(conduit, hole, last.wrapping_add(1) & mask, missing, acc);
                    SnVerdict::Gap { missing, hole }
                }
            }
        };
        match verdict {
            SnVerdict::Continuous => steps.follows = steps.follows.saturating_add(1),
            SnVerdict::Duplicate
            | SnVerdict::OutOfWindow
            | SnVerdict::Gap { .. }
            | SnVerdict::Reordered { .. } => {
                steps.breaks = steps.breaks.saturating_add(1);
            }
            SnVerdict::Baseline | SnVerdict::WithoutResolution => {}
        }
        match verdict {
            SnVerdict::Duplicate => acc.duplicates = acc.duplicates.saturating_add(1),
            SnVerdict::OutOfWindow => acc.out_of_window = acc.out_of_window.saturating_add(1),
            SnVerdict::Reordered { .. } => acc.reordered = acc.reordered.saturating_add(1),
            SnVerdict::Gap { missing, .. } => {
                acc.gaps = acc.gaps.saturating_add(1);
                // A gap is a distance in the session's window, up to 2^62 - 2 at
                // the widest, so a handful of them overflow the sum. The total
                // is a floor ("at least this many were lost"), and a floor that
                // cannot grow further sticks at the top rather than wrapping to
                // a small wrong number or panicking.
                acc.missing = acc.missing.saturating_add(missing);
            }
            _ => {}
        }
        // A stale, duplicated or late SN does NOT move the baseline — the same
        // rule `RxSn::admit` applies on the participant side, and for the same
        // reason: letting a reordered datagram rewind the counter would turn
        // the next in-order frame into a fabricated gap.
        if !matches!(
            verdict,
            SnVerdict::Duplicate | SnVerdict::OutOfWindow | SnVerdict::Reordered { .. }
        ) {
            *slot = Some(sn);
        }
        Some(verdict)
    }

    /// R311y585 (A4) — the key-expression bindings observed so far.
    ///
    /// Read it to turn a decoded message's numeric `WireExpr` into a path:
    /// `tables.resolve(frame.direction, &push.keyexpr)`. The direction must
    /// be the one the MESSAGE travelled, because the wire expression's `M`
    /// bit is read relative to its sender.
    #[cfg(all(feature = "dissect", feature = "codec-declare"))]
    pub fn keyexprs(&self) -> &crate::passive_keyexpr::KeyexprTables {
        &self.keyexprs
    }

    /// Fold every `Declare` in a freshly-walked batch into the tables.
    #[cfg(all(feature = "dissect", feature = "codec-declare"))]
    fn fold_keyexprs(&mut self, direction: Direction, batch: &BatchParse) {
        for m in &batch.messages {
            if let crate::network_message::NetworkMessage::Declare(d) = m {
                self.keyexprs.observe_declare(direction, d);
            }
        }
    }

    /// R311y584 (A3) — decode ONE datagram, which is one whole BATCH.
    ///
    /// The datagram sibling of [`Self::next_frame`], and a separate entry
    /// point rather than a flag on that one, because the FRAMING differs and
    /// nothing else does. A datagram link carries no length prefix at all —
    /// UDP preserves the boundary of the unit, so the datagram itself delimits
    /// the batch — which means there is no buffer to append to, no boundary to
    /// search for, and no desynchronisation to recover from. Everything ABOVE
    /// the framing is shared: the same fold, the same negotiated context, the
    /// same [`Carried`] decode.
    ///
    /// R311y631 (§1.2b) — it returns the messages the datagram held, which is
    /// not always one. The `Vec` is the point: a caller cannot read the first
    /// element and be silently correct, which is what the previous signature
    /// let every caller do. See `Self::decode_framing_unit` for the upstream
    /// evidence that a datagram batches.
    ///
    /// `offset` is whatever coordinate the caller wants the frames reported
    /// against — a packet index, a byte offset into a file. This layer never
    /// interprets it, because for a datagram there is no stream for it to be
    /// an offset INTO; [`PassiveFrame::batch_index`] separates messages that
    /// share one.
    ///
    /// Infallible in the [`PassiveStall`] sense: a datagram is either
    /// decodable or not, and "not" arrives as an `Err` inside
    /// [`PassiveFrame::frame`] rather than as a reason to wait for more bytes.
    /// An EMPTY datagram yields an empty `Vec` — there is no message in it to
    /// report, and inventing an `Err` for one would be a decode failure this
    /// reader made up.
    pub fn next_datagram(
        &mut self,
        direction: Direction,
        bytes: &[u8],
        offset: usize,
    ) -> Vec<PassiveFrame> {
        self.next_datagram_on(direction, bytes, offset, LinkHandshake::Present)
    }

    /// R311y608 — the same, told whether the link that carried it HAS a
    /// handshake.
    ///
    /// # Why an observer needs to be told
    ///
    /// A handshake is a property of the LINK, not of the bytes. pico gives
    /// every multicast-capability link — UDP multicast and its raweth L2 link
    /// alike — the multicast receive path, and that path takes an INIT or an
    /// OPEN and deliberately does nothing with it: "multicast transports are
    /// not expected to handle INIT messages"
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c:493-504`). It decodes
    /// the message and drops it on the floor.
    ///
    /// An observer that FOLDS one has invented a session no participant has:
    /// the peer's zid, its lease and its negotiated capabilities all enter a
    /// context that describes nothing, and every frame reported afterwards is
    /// judged against it — including [`PassiveFrame::exceeds_negotiated_batch`],
    /// which would then flag violations of a ceiling nobody agreed to.
    ///
    /// The message is still REPORTED, and flagged
    /// ([`PassiveFrame::inadmissible_on_link`]). Dropping it would hide the one
    /// thing worth seeing: an INIT on a link that cannot have one is an
    /// anomaly, and a dissector that shows nothing there is indistinguishable
    /// from one that failed to decode.
    ///
    /// The raweth case is the one that made this reachable, and it is
    /// reachable ONLY through the link type: pico sets
    /// `Z_LINK_CAP_TRANSPORT_RAWETH` on every raweth link unconditionally
    /// (`src/transport/raweth/link.c:476`) and routes it into
    /// `_z_new_transport_multicast` (`src/transport/multicast/transport.c:42`),
    /// whatever the destination MAC is — its own default mapping addresses
    /// `aa:bb:cc:dd:ee:ff` (`raweth/link.c:66`), whose I/G bit is CLEAR, so a
    /// reader that judged L2 multicast by that bit would miss pico's default
    /// deployment entirely.
    pub fn next_datagram_on(
        &mut self,
        direction: Direction,
        bytes: &[u8],
        offset: usize,
        handshake: LinkHandshake,
    ) -> Vec<PassiveFrame> {
        self.next_datagram_at(direction, bytes, offset, handshake, self.observed_at_ns)
    }

    /// [`Self::next_datagram_on`], with the capture instant of the unit stated
    /// by the caller, in nanoseconds, instead of read off the observer's clock.
    ///
    /// For a source whose units are not delivered in the packet that carried
    /// them: a WebSocket message is read out of a byte stream, and the packet of
    /// its first byte is known to the layer that reassembled the stream and to
    /// no one else. The datagram links pass the observer's clock, which for
    /// them IS the packet's instant.
    pub fn next_datagram_at(
        &mut self,
        direction: Direction,
        bytes: &[u8],
        offset: usize,
        handshake: LinkHandshake,
        instant: Option<u64>,
    ) -> Vec<PassiveFrame> {
        self.next_datagram_unit_at(direction, bytes, offset, handshake, instant)
            .map_or_else(Vec::new, |unit| unit.frames)
    }

    /// [`Self::next_datagram_on`], as a whole unit with the context it was read
    /// in: what [`Self::next_unit_with`] is to a stream.
    ///
    /// What a holder needs that keeps a datagram's records as index entries and
    /// reads them again from its bytes ([`redecode_unit`]). `None` for a unit
    /// that yields no record (a batch header alone).
    pub fn next_datagram_unit_on(
        &mut self,
        direction: Direction,
        bytes: &[u8],
        offset: usize,
        handshake: LinkHandshake,
    ) -> Option<ReadUnit> {
        self.next_datagram_unit_at(direction, bytes, offset, handshake, self.observed_at_ns)
    }

    /// [`Self::next_datagram_unit_on`], with the capture instant of the unit
    /// stated by the caller, as [`Self::next_datagram_at`] takes it.
    pub fn next_datagram_unit_at(
        &mut self,
        direction: Direction,
        bytes: &[u8],
        offset: usize,
        handshake: LinkHandshake,
        instant: Option<u64>,
    ) -> Option<ReadUnit> {
        let start = self.context;
        // `prefix_width` 0 rather than one of the two stream widths: a datagram
        // has no prefix, and reporting 2 here would be a measurement of
        // nothing. `resync` `None`: a datagram link has no framing to lose, so
        // there is no boundary to be wrong about.
        //
        // R311y611 — AND THIS IS THE PATH WHERE NOBODY WAS SAYING ANYTHING
        // about reserved header bits: a datagram has no header gate, and
        // `parse_inbound` dispatches on `header & 0x1F` and ignores the
        // reserved bits exactly as zenoh's own decoder does. The walk reads
        // them per message.
        //
        // R2206 (open-debt item 561) — AND THE SPACE IS THE CALLER'S INDEX, not
        // a byte count. This path has no stream to count bytes in; `offset` is
        // whatever coordinate the caller had for the thing that carried these
        // bytes, which for every caller in this tree is a capture packet index.
        // Saying so HERE is the fix for item 561: the capture layer used to say
        // it a second time, from a match over its message lists, and the serial
        // line was labelled with the answer the OTHER caller of this function
        // deserved.
        let frames = self.decode_framing_unit(
            direction,
            bytes,
            UnitSource {
                anchor: Anchor::packet(offset),
                prefix_width: 0,
                // One instant for the whole unit: a datagram IS one packet, and
                // a ws message's first byte was resolved by the caller.
                instant_of: &|_| instant,
            },
            handshake,
            None,
        );
        (!frames.is_empty()).then_some(ReadUnit {
            start: Some(start),
            frames,
        })
    }

    /// R311y583 (A2) — what this session's chain router makes of one
    /// `Fragment`: the batch it completed, or how far the chain has got.
    ///
    /// The one part of [`carried_of`] that depends on the fragments before
    /// this one, and therefore the one a re-read cannot answer from the unit's
    /// bytes (see [`FragmentFate`]). Runs AFTER the fold, so the context this
    /// reads is the one in force for this frame rather than the one before it.
    ///
    /// A fragment chain is timed by the OBSERVER's clock and not by the
    /// message's own instant ([`PassiveFrame::observed_at_ns`]): the deadline
    /// sweep that expires chains runs on that clock, and a chain's age has to be
    /// measured on the clock that does the expiring. What a record SAYS about
    /// when it was captured and when this reader judges a chain stale are two
    /// questions, and only the first was ever wrong.
    #[cfg(feature = "reassembly")]
    fn ingest_fragment(
        &mut self,
        direction: Direction,
        fragment: FragmentView<'_>,
    ) -> FragmentReading {
        let FragmentView {
            reliable,
            sn,
            more,
            payload,
            priority,
            markers,
        } = fragment;
        // The ring is the InitAck's, or on a link with no handshake the one
        // this direction's JOIN states. Without one the router is told so and
        // follows a chain on plain `+1` steps, which are consecutive on every
        // ring; it is never handed a guessed mask (see [`FlowContext::sn_mask`]).
        // The step it cannot judge ends the chain as `Unresolvable`, below.
        let ring = self
            .context
            .sn_mask_of(direction)
            .map_or(SnRing::Unknown, SnRing::Known);
        let markers_on = self.context.fragmentation_markers();
        let idx = usize::from(direction == Direction::B);
        // Read BEFORE the router is borrowed: the clock and the router are both
        // fields of `self`.
        let now_ms = self.now_ms();
        let router = side_mut(self.reasm.make(), idx);
        router.set_fragmentation_markers(markers_on);
        let mut joined: Option<Vec<u8>> = None;
        // The peer key is the DIRECTION, one byte, because an observer holds
        // one router per half-session (see the field docs).
        let key = [idx as u8];
        let outcome = router.ingest_in_ring(
            ReasmFragment {
                peer_key: &key,
                reliable,
                sn,
                more: u8::from(more),
                payload,
                priority,
                markers,
            },
            ring,
            // R311y594 — the observation instant, which an observer takes from
            // the capture rather than from the host (see `now_ms`). Stays 0 for
            // a caller that never advances it, and a deadline armed at 0 against
            // the default `u64::MAX` window is unreachable — so this is the
            // previous behaviour until someone supplies a clock.
            now_ms,
            |bytes| joined = Some(bytes.to_vec()),
        );
        let fate = match joined {
            Some(bytes) => FragmentFate::Joined(bytes),
            // The one outcome that is not a chain's progress or a loss the
            // router judged: the fragment it could not place.
            None if outcome == IngestOutcome::Aborted(AbortReason::Unresolvable) => {
                FragmentFate::WithoutResolution
            }
            None => FragmentFate::Pending(outcome),
        };
        FragmentReading {
            fate,
            displaced: router.displaced_by_last_ingest(),
        }
    }

    /// Advance the observed context by one decoded frame, and note the two
    /// per-direction facts the session keeps beside it.
    ///
    /// The context's part is [`FlowContext::fold_frame`], which a re-read of
    /// the unit repeats. The lease a direction's first Open states and the
    /// Close it carried are this session's own record and are written here
    /// only.
    fn fold(&mut self, direction: Direction, frame: &InboundFrame) {
        self.context.fold_frame(direction, frame);
        let seat = usize::from(direction == Direction::B);
        match frame {
            // R3054 — the first Open of a direction states its lease, in
            // milliseconds: the wire's seconds form is already projected back
            // during parse. First wins, like `init_seen`, because a repeated
            // Open is a replay and not a new announcement.
            InboundFrame::Open { body, .. } => {
                side_mut(&mut self.lease_ms, seat).get_or_insert(body.lease);
                side_mut(&mut self.initial_sn, seat).get_or_insert(body.initial_sn);
            }
            // The zid a direction's first Init states, first wins as the
            // lease does: the sender's half of the origin derivation.
            InboundFrame::Init { body, .. } => {
                let wire = body.zid.as_slice();
                let mut zid = [0u8; 16];
                let len = wire.len().min(zid.len());
                for (into, byte) in zid.iter_mut().zip(wire) {
                    *into = *byte;
                }
                side_mut(&mut self.init_zid, seat).get_or_insert((zid, len as u8));
            }
            InboundFrame::Close { .. } => *side_mut(&mut self.close_seen, seat) = true,
            #[cfg(feature = "codec-join")]
            InboundFrame::Join {
                body, extensions, ..
            } => {
                let stated = JoinStatement::of(body, extensions);
                if *side(&self.joined, seat) != Some(stated) {
                    *side_mut(&mut self.joined, seat) = Some(stated);
                    self.start_sns_at_join(seat, body, extensions);
                }
            }
            _ => {}
        }
    }

    /// Start `seat`'s SN conduits where its JOIN says the sender's next frame
    /// is, on the ring the JOIN states, as a receiver does for a sender it
    /// learns: each conduit holds the SN BEFORE `next_sn`, so a frame at
    /// `next_sn` follows and a frame past it is a gap
    /// (`io/zenoh-transport/src/common/priority.rs` @ `// Set the sequence number in the state as it had received a message with sn - 1`).
    ///
    /// Run for a sender's first JOIN and for a JOIN that makes it another
    /// sender ([`JoinStatement`]), and for no other. A later JOIN of the same
    /// sender moves nothing, as upstream's receiver checks it and keeps its
    /// state (`io/zenoh-transport/src/multicast/rx.rs` @ `pub(super) fn handle_join_from_peer(`):
    /// a frame lost before it is counted by the frame that follows, against the
    /// last one seen.
    ///
    /// With the QoS extension every priority starts at its own pair and the
    /// body's `next_sn` is not read; without it the body's pair starts the
    /// default priority, the only one a sender without QoS sends on. An SN the
    /// ring cannot hold starts nothing, as upstream's `SeqNum::set` refuses it
    /// (`io/zenoh-transport/src/common/seq_num.rs` @ `bail!("The sequence number value must be smaller than the resolution");`),
    /// and neither does an extension whose body does not read: that conduit's
    /// first frame is its baseline.
    #[cfg(feature = "codec-join")]
    fn start_sns_at_join(
        &mut self,
        seat: usize,
        body: &wz_codecs::join::JoinOwned,
        extensions: &[ExtEntryOwned],
    ) {
        use crate::ext_view::ExtEntryView as _;
        use crate::qos::Priority;
        // The holes of the sender's earlier SNs can no longer be filled.
        side_mut(&mut self.sn_holes, seat).retire(side_mut(&mut self.sn_accounting, seat));
        let last = side_mut(&mut self.sn_last, seat);
        *last = [None; SN_CONDUITS];
        // The SNs kept before this sender had a ring belong to no ring; the
        // JOIN replaces them, so the next frame must not clear what it wrote.
        *side_mut(&mut self.sn_unringed, seat) = false;
        let Some(caps) = *side(&self.context.joined_caps, seat) else {
            return;
        };
        let mask = crate::sn::wire::mask_from_res(caps.seq_num_res);
        let mut start = |priority: Priority, [next_reliable, next_best_effort]: [u64; 2]| {
            for (reliable, sn) in [(true, next_reliable), (false, next_best_effort)] {
                if sn & !mask == 0 {
                    if let Some(slot) = last.get_mut(sn_conduit(priority, reliable)) {
                        *slot = Some(crate::sn::wire::decrement(mask, sn));
                    }
                }
            }
        };
        match join_qos_ext(extensions) {
            Some(ext) => {
                if let Some(pairs) = ext.plain_zbuf().and_then(crate::join_decode::qos_next_sns) {
                    for (wire, pair) in (0u8..).zip(pairs) {
                        start(Priority::from_wire(wire), pair);
                    }
                }
            }
            None => start(
                Priority::DEFAULT,
                [body.next_sn_reliable, body.next_sn_best_effort],
            ),
        }
    }

    fn stream_mut(&mut self, direction: Direction) -> &mut DirectionStream {
        match direction {
            Direction::A => &mut self.a,
            Direction::B => &mut self.b,
        }
    }

    fn stream(&self, direction: Direction) -> &DirectionStream {
        match direction {
            Direction::A => &self.a,
            Direction::B => &self.b,
        }
    }
}

impl FlowContext {
    /// Advance this context by one decoded frame.
    ///
    /// Init folds the capabilities (once per direction). Open advances to
    /// Established — and only from `InitComplete`, so a capture that starts
    /// mid-session and sees an Open with no Inits does NOT claim a
    /// negotiation it never observed. Close ends the session, and settles
    /// nothing about the negotiation: it moves the phase and leaves
    /// [`FlowContext::init_seen`] as it found it, so a flow that begins at its
    /// Close reads `Closed` and `negotiated() == false`.
    ///
    /// A function of the context and the frame alone, which is what lets a
    /// unit be read again from the context in force at its front (see
    /// [`redecode_unit`]).
    fn fold_frame(&mut self, direction: Direction, frame: &InboundFrame) {
        match frame {
            InboundFrame::Init {
                is_ack,
                body,
                extensions,
                ..
            } => {
                let idx = usize::from(direction == Direction::B);
                if *side(&self.init_seen, idx) {
                    return;
                }
                *side_mut(&mut self.init_seen, idx) = true;
                self.fold_init(extensions);
                self.shm.fold_init(*is_ack, extensions);
                self.fold_version(*is_ack, body.version);
                // See `FlowContext::caps`.
                let stated = PeerInitCaps::from_init_body(body.s.map(|s| (s.sn_res, s.batch_size)));
                let batch_size = self
                    .init_batch
                    .map_or(stated.batch_size, |seen| seen.min(stated.batch_size));
                self.init_batch = Some(batch_size);
                if *is_ack {
                    self.caps = Some(stated);
                }
                if let Some(caps) = &mut self.caps {
                    caps.batch_size = batch_size;
                }
                self.phase = if self.negotiated() {
                    SessionPhase::InitComplete
                } else {
                    SessionPhase::HalfInit
                };
            }
            InboundFrame::Open {
                is_ack, extensions, ..
            } => {
                // R2789 (open debt 812) — the DIRECTION's own transition. The
                // phase below is the session's and still moves on the first
                // Open; the width does not, because the peer is still narrow
                // until it carries its own.
                *side_mut(&mut self.open_seen, usize::from(direction == Direction::B)) = true;
                self.shm.fold_open(*is_ack, extensions);
                if self.phase == SessionPhase::InitComplete {
                    self.phase = SessionPhase::Established;
                }
            }
            InboundFrame::Close { .. } => self.phase = SessionPhase::Closed,
            // Every JOIN, not the first one only: a sender that restarts with
            // another ring says so in its next JOIN, and the ring is what the
            // JOIN states now ([`Self::joined_caps`]). Where the SNs start is
            // the session's record, not the context's
            // ([`PassiveSession::fold`]).
            #[cfg(feature = "codec-join")]
            InboundFrame::Join { body, .. } => {
                *side_mut(
                    &mut self.joined_caps,
                    usize::from(direction == Direction::B),
                ) = Some(PeerInitCaps::from_join_body(
                    body.s.as_ref().map(|s| (s.sn_res, s.batch_size)),
                ));
            }
            _ => {}
        }
    }
}

/// What one sender's JOIN says about who it is, the facts upstream's receiver
/// holds a known sender to.
///
/// A JOIN from a sender already known that states another value of any of
/// these is not that sender any more: upstream's receiver refuses it as
/// "Inconsistent parameters" and tears the transport down
/// (`io/zenoh-transport/src/multicast/rx.rs` @ `|| join.resolution != peer.resolution`
/// and `io/zenoh-transport/src/multicast/link.rs` @ `zenoh_runtime::ZRuntime::Net.spawn(async move { c_transport.delete().await });`),
/// so the next JOIN from it is a new sender's. The version is not
/// here because a JOIN of another version is not decoded at all, and the batch
/// size is not because upstream does not compare it.
#[cfg(feature = "codec-join")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct JoinStatement {
    zid: [u8; 16],
    zid_len: u8,
    whatami: u8,
    seq_num_res: u8,
    req_id_res: u8,
    lease_ms: u64,
    qos: bool,
}

#[cfg(feature = "codec-join")]
impl JoinStatement {
    fn of(body: &wz_codecs::join::JoinOwned, extensions: &[ExtEntryOwned]) -> Self {
        let caps = PeerInitCaps::from_join_body(body.s.as_ref().map(|s| (s.sn_res, s.batch_size)));
        let wire_zid = body.zid.as_slice();
        let mut zid = [0u8; 16];
        let zid_len = wire_zid.len().min(zid.len());
        for (into, byte) in zid.iter_mut().zip(wire_zid) {
            *into = *byte;
        }
        Self {
            zid,
            zid_len: zid_len as u8,
            whatami: body.whatami(),
            seq_num_res: caps.seq_num_res,
            req_id_res: caps.req_id_res,
            lease_ms: body.lease,
            qos: join_qos_ext(extensions).is_some(),
        }
    }
}

/// The JOIN QoS extension of a decoded chain, if it carries one: the last entry of it, as
/// upstream's Join decoder reads a repeated one (`commons/zenoh-codec/src/transport/join.rs` @
/// `ext_qos = Some(q);`) and every reader of a received chain picks one
/// ([`crate::ext_view::last_by_eid`]).
#[cfg(feature = "codec-join")]
fn join_qos_ext(extensions: &[ExtEntryOwned]) -> Option<&ExtEntryOwned> {
    crate::ext_view::last_by_eid(extensions, crate::join_decode::JOIN_QOS_EXT_EID)
}

/// What a `Fragment` came to, as the chain router judged it.
///
/// The one per-message outcome of the walk that depends on OTHER messages:
/// whether this fragment completed a chain depends on every fragment before it,
/// so a re-read of one unit cannot work it out and is handed it instead (see
/// [`MessageFacts::fragment`]).
#[cfg(feature = "reassembly")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FragmentFate {
    /// The fragment completed its chain; the bytes are the joined batch.
    Joined(Vec<u8>),
    /// The router could not place the fragment on any ring
    /// ([`Carried::FragmentWithoutResolution`]).
    WithoutResolution,
    /// The chain's progress, or the loss the router judged
    /// ([`Carried::Fragment`]).
    Pending(IngestOutcome),
}

/// What the chain router made of one `Fragment`: the fragment's own fate, and
/// the other open chain the same ingest ended.
///
/// Two facts because one fragment can decide two chains: its own, and one it
/// displaced (a restart on its key, or the oldest chain under an oldest-wins
/// pool). Both depend on the fragments before it, so a re-read is handed both
/// ([`MessageFacts::fragment`], [`MessageFacts::displaced`]).
#[cfg(feature = "reassembly")]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FragmentReading {
    fate: FragmentFate,
    displaced: Option<DisplacedChain>,
}

/// The parts of a decoded `Fragment` the chain router reads.
#[cfg(feature = "reassembly")]
#[derive(Debug, Clone, Copy)]
struct FragmentView<'a> {
    reliable: bool,
    sn: u64,
    more: bool,
    payload: &'a [u8],
    priority: crate::qos::Priority,
    markers: crate::extfragment::FragmentMarkers,
}

/// The one framing unit a walk reads, and what the caller knows about where
/// it came from.
#[derive(Debug, Clone, Copy)]
pub struct UnitInput<'a> {
    /// The direction the unit travelled.
    pub direction: Direction,
    /// The unit's bytes as they crossed the wire: past a stream unit's length
    /// prefix, the whole of a datagram.
    pub bytes: &'a [u8],
    /// Where the unit stands, in the space the caller counted in.
    pub anchor: Anchor,
    /// Width of the length prefix that framed it; `0` for a datagram.
    pub prefix_width: usize,
    /// Whether the link the unit arrived on carries a handshake.
    pub handshake: LinkHandshake,
    /// `Some` when `bytes` are an lz4 batch already opened, with the length the
    /// batch had on the wire; `None` for bytes as they crossed it.
    pub opened: Option<usize>,
}

/// A stream unit's first byte past its length prefix, as
/// [`PassiveSession::take_chain_front`] hands it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFront {
    /// The byte's offset in its direction's stream.
    pub offset: usize,
    /// The byte.
    pub byte: u8,
}

/// Every record of one framing unit, as [`PassiveSession::next_unit_with`]
/// hands it out.
#[derive(Debug)]
pub struct ReadUnit {
    /// The context in force before the unit's first record was folded: what
    /// [`UnitFacts::start`] asks for. `None` for the queued rest of a unit whose
    /// front was handed out a record at a time.
    pub start: Option<FlowContext>,
    /// The unit's records, in order; never empty.
    pub frames: Vec<PassiveFrame>,
}

/// What a framing unit's walk asks of the reader it walks for.
///
/// [`walk_unit`] decides everything one unit's bytes and the flow's context
/// decide. What it cannot decide alone it asks through this trait: the context
/// it reads and folds, the capture instant of a byte, the SN verdict (which
/// depends on the previous SN of the same conduit) and the fate of a fragment
/// (which depends on the fragments before it). The counters a session keeps
/// are told through it as well, so a reader that keeps none ignores them.
///
/// Two readers answer: a [`PassiveSession`] reading the capture for the first
/// time, which judges and counts, and [`redecode_unit`]'s, which replays the
/// first reading's answers ([`UnitFacts`]).
trait UnitJudge {
    /// The context in force, which the walk reads and folds in place.
    fn context(&mut self) -> &mut FlowContext;
    /// The capture instant of the byte `from_unit_start` bytes from the unit's
    /// first byte (its length prefix, for a stream unit).
    fn instant_of(&self, from_unit_start: usize) -> Option<u64>;
    /// Fold one admissible decoded frame: the context's part and the reader's.
    fn fold(&mut self, direction: Direction, frame: &InboundFrame);
    /// The SN verdict of the message at `index` in the unit.
    fn track_sn(
        &mut self,
        direction: Direction,
        index: usize,
        frame: &Result<InboundFrame, InboundParseError>,
    ) -> Option<SnVerdict>;
    /// What the `Fragment` at `index` in the unit came to.
    #[cfg(feature = "reassembly")]
    fn fragment(
        &mut self,
        direction: Direction,
        index: usize,
        fragment: FragmentView<'_>,
    ) -> FragmentReading;
    /// A batch of network messages the walk has read.
    fn batch_read(&mut self, direction: Direction, batch: &BatchParse);
    /// A record of `seat`'s direction captured at `instant`.
    fn note_last_seen(&mut self, seat: usize, instant: Option<u64>);
    /// A unit of `seat`'s direction that read whole in only one of the two
    /// batch-header readings, behind a header byte when `headed`, in a capture
    /// that holds no Init.
    fn count_batch_header_unit(&mut self, seat: usize, headed: bool);
    /// A unit of `seat`'s direction that read whole and holds no handshake
    /// message: `wire_len` bytes on the wire, its Frames and Fragments
    /// carrying `largest_sn` at most ([`UnitExtents`]).
    fn note_unit_extent(&mut self, seat: usize, wire_len: usize, largest_sn: Option<u64>);
    /// `bytes` of the unit that no decoded message accounts for.
    fn count_unaccounted(&mut self, seat: usize, bytes: u64);
    /// A message whose header sets a bit its MID does not define.
    fn count_reserved_header(&mut self, seat: usize);
    /// A message carrying a mandatory extension its space does not define.
    fn count_undefined_mandatory_ext(&mut self, seat: usize);
}

/// A [`PassiveSession`] reading a unit for the first time: it judges, folds
/// and counts.
struct LiveJudge<'s, 'f> {
    session: &'s mut PassiveSession,
    instant_of: &'f dyn Fn(usize) -> Option<u64>,
}

impl UnitJudge for LiveJudge<'_, '_> {
    fn context(&mut self) -> &mut FlowContext {
        &mut self.session.context
    }

    fn instant_of(&self, from_unit_start: usize) -> Option<u64> {
        (self.instant_of)(from_unit_start)
    }

    fn fold(&mut self, direction: Direction, frame: &InboundFrame) {
        self.session.fold(direction, frame);
    }

    fn track_sn(
        &mut self,
        direction: Direction,
        _index: usize,
        frame: &Result<InboundFrame, InboundParseError>,
    ) -> Option<SnVerdict> {
        self.session.track_sn(direction, frame)
    }

    #[cfg(feature = "reassembly")]
    fn fragment(
        &mut self,
        direction: Direction,
        _index: usize,
        fragment: FragmentView<'_>,
    ) -> FragmentReading {
        self.session.ingest_fragment(direction, fragment)
    }

    fn batch_read(&mut self, direction: Direction, batch: &BatchParse) {
        #[cfg(all(feature = "dissect", feature = "codec-declare"))]
        self.session.fold_keyexprs(direction, batch);
        #[cfg(not(all(feature = "dissect", feature = "codec-declare")))]
        let _ = (direction, batch);
    }

    fn note_last_seen(&mut self, seat: usize, instant: Option<u64>) {
        self.session.note_last_seen(seat, instant);
    }

    fn count_batch_header_unit(&mut self, seat: usize, headed: bool) {
        let seen = side_mut(&mut self.session.batch_header_evidence, seat);
        if headed {
            seen.headed_units = seen.headed_units.saturating_add(1);
        } else {
            seen.plain_units = seen.plain_units.saturating_add(1);
        }
    }

    fn note_unit_extent(&mut self, seat: usize, wire_len: usize, largest_sn: Option<u64>) {
        let seen = side_mut(&mut self.session.unit_extents, seat);
        seen.longest_unit = seen.longest_unit.max(wire_len as u64);
        seen.largest_sn = seen.largest_sn.max(largest_sn);
    }

    fn count_unaccounted(&mut self, seat: usize, bytes: u64) {
        let count = side_mut(&mut self.session.unaccounted_batch_bytes, seat);
        *count = count.saturating_add(bytes);
    }

    fn count_reserved_header(&mut self, seat: usize) {
        let count = side_mut(&mut self.session.reserved_headers, seat);
        *count = count.saturating_add(1);
    }

    fn count_undefined_mandatory_ext(&mut self, seat: usize) {
        let count = side_mut(&mut self.session.undefined_mandatory_exts, seat);
        *count = count.saturating_add(1);
    }
}

/// R311y631 (§1.2b) — the walk [`PassiveSession::decode_framing_unit`]
/// describes: every transport message of one framing unit, in order.
///
/// Everything here follows from the unit's bytes and the context `judge`
/// holds; what does not is asked of `judge` (see [`UnitJudge`]). That split is
/// what lets a unit be read a second time, from its bytes and the first
/// reading's answers, and come out the same ([`redecode_unit`]).
///
/// `unread` is how much longer the unit was than `input`'s bytes, which then
/// end inside its last payload.
fn walk_unit(
    judge: &mut dyn UnitJudge,
    input: UnitInput<'_>,
    mut resync: Option<StreamResync>,
    unread: usize,
) -> Vec<PassiveFrame> {
    let UnitInput {
        direction,
        bytes,
        anchor,
        prefix_width,
        handshake,
        opened,
    } = input;
    let wire_len = opened.unwrap_or(bytes.len().saturating_add(unread));
    let Anchor {
        offset,
        space: offset_space,
    } = anchor;
    // The end of the bytes this unit was handed as, which is what the wire
    // carried whether or not the body turns out to be an lz4 batch.
    let wire_end = (offset_space == OffsetSpace::StreamBytes)
        .then(|| offset.saturating_add(prefix_width).saturating_add(wire_len));
    // Whether any byte of the unit went unaccounted for, which with every
    // message decoded is what "read whole" means.
    let mut unaccounted = false;
    // Whether a Frame's records failed the batch as upstream's batch reader
    // reads it. Those bytes are the record walk's unparsed tail, which the
    // capture report counts already, so they are not counted unaccounted too.
    let mut batch_failed = false;
    // The unit's own first byte, past the prefix: the instant of a unit that is
    // not read message by message (one that failed to decompress, and the lz4
    // arm below, whose messages sit in a buffer this reader made and have no
    // byte on the wire to ask about).
    let unit_instant = judge.instant_of(prefix_width);
    // R3054 — every unit that reaches this walk produces at least one record,
    // decodable or not, so this is where a direction's last-seen instant is
    // written. It is `None` until the observer was given a clock, and an
    // observer that has one never loses it, so there is no earlier reading for
    // a clockless unit to erase.
    //
    // The record's own instant, which for a unit that waited behind a hole is
    // the instant of its packet and not of the moment it was read. The LATEST
    // such instant: records of one direction come out in stream order, and a
    // segment captured out of order can put an earlier packet behind a later
    // one, which must not make the direction look to have fallen silent.
    let seat = usize::from(direction == Direction::B);
    judge.note_last_seen(seat, unit_instant);
    // R311y585 (A5) — the ceiling is on what the WIRE carried, so it is judged
    // on these bytes and not on anything decompressed out of them. Never true
    // before an InitAck, or a JOIN of this direction where there is no
    // handshake: see [`PassiveFrame::exceeds_negotiated_batch`].
    let exceeds_negotiated_batch = judge
        .context()
        .batch_size_of(direction)
        .is_some_and(|max| wire_len > max as usize);
    // THE BATCH HEADER, INFERRED. With no Init in the capture nothing
    // negotiated the header, and a compressed session's batches carry it all
    // the same. A unit that does not read whole in the direction's current
    // reading and does read whole in the other one moves the direction to the
    // other: behind a header byte the sender could have written, or as it
    // stands. Unit by unit and both ways, because the bytes ahead of the first
    // true boundary of a stream joined mid-unit are noise, and noise can read
    // whole behind a header once; a reading that stuck would then refuse every
    // real unit after it. The probes have no side effect, so the walk below is
    // the only reading the unit gets. Every unit that decides is counted, the
    // ones that keep the direction's reading as well as the ones that move it:
    // that count is what the inference rests on
    // ([`PassiveSession::batch_header_evidence`]).
    if opened.is_some() {
        // A batch that was opened had the header, whatever told its reader so.
        if judge.context().holds_no_init() {
            judge.context().set_batch_header_inferred(direction, true);
        }
    } else if handshake == LinkHandshake::Present
        && judge.context().holds_no_init()
        && !bytes.is_empty()
    {
        let header_byte = bytes
            .first()
            .is_some_and(|byte| byte & !BATCH_HEADER_COMPRESSION == 0);
        let plain_whole = unit_reads_whole(bytes);
        let headed_whole = header_byte && headed_unit_reads_whole(bytes);
        if plain_whole != headed_whole {
            judge
                .context()
                .set_batch_header_inferred(direction, headed_whole);
            judge.count_batch_header_unit(seat, headed_whole);
        }
    }
    // THE BATCH HEADER, where this direction has one. See
    // `FlowContext::batch_header_active` for where upstream puts it. A
    // multicast link has no handshake to have negotiated it on.
    let headed = handshake == LinkHandshake::Present
        && judge.context().batch_header_active(direction)
        && !bytes.is_empty();
    let plain: Vec<u8>;
    // `unit` is what the messages are read out of and `pos` where the first one
    // starts in it. The bit-clear arm keeps the WIRE bytes and steps over the
    // header, so every coordinate below still points at the capture; only the
    // lz4 arm reads out of a buffer this reader made.
    let (unit, mut pos, decompressed): (&[u8], usize, bool) = if opened.is_some() {
        (bytes, 0, true)
    } else if !headed {
        (bytes, 0, false)
    } else if bytes
        .first()
        .is_some_and(|byte| byte & BATCH_HEADER_COMPRESSION == 0)
    {
        (bytes, 1, false)
    } else {
        match decompress_unit(bytes) {
            Some(p) => {
                plain = p;
                (&plain, 0, true)
            }
            None => {
                judge.count_unaccounted(seat, bytes.len() as u64);
                return alloc::vec![PassiveFrame {
                    direction,
                    stream_offset: offset,
                    offset_space,
                    batch_index: 0,
                    unit_offset: 0,
                    unit_len: bytes.len(),
                    wire_end,
                    batch_offset: None,
                    undefined_mandatory_ext: None,
                    names_no_zid: false,
                    prefix_width,
                    frame: Err(InboundParseError::CompressionFailed),
                    context: *judge.context(),
                    exceeds_negotiated_batch,
                    body: Body::Held,
                    payload_unread: 0,
                    carried: Carried::Undecompressible,
                    inadmissible_on_link: false,
                    #[cfg(feature = "codec-frame")]
                    sn_verdict: None,
                    resync: resync.take(),
                    observed_at_ms: unit_instant.map(|ns| ns / NANOS_PER_MILLI),
                    observed_at_ns: unit_instant,
                    reserved_header_bits: 0,
                    decompressed: None,
                    unit_read_whole: false,
                    foreign_version: None,
                }];
            }
        }
    };
    let front = pos;
    let mut out = Vec::new();
    let mut batch_index = 0usize;
    while let Some(rest) = unit.get(pos..).filter(|rest| !rest.is_empty()) {
        // R311y611 (§1.4b) — counted BEFORE the admissibility branch below: a
        // reserved bit is a fact about the SENDER's wire-spec vintage, and it is
        // one whether or not this link was entitled to carry the message. Read
        // off THIS message's header, so a batch's second message is judged as
        // well as its first — the stream path's credible-header gate gets to
        // see only the first.
        let lean_network = rest
            .first()
            .is_some_and(|lead| judge.context().reads_bare_network(direction, *lead));
        // Transport flags have no meaning on a bare network header.
        let reserved = rest
            .first()
            .filter(|_| !lean_network)
            .and_then(|h| wz_codecs::wire_const::reserved_transport_flags(*h))
            .unwrap_or(0);
        if reserved != 0 {
            judge.count_reserved_header(seat);
        }
        #[cfg(feature = "codec-frame")]
        let parsed = if lean_network {
            Ok((
                InboundFrame::Network {
                    payload: rest.to_vec(),
                },
                rest.len(),
            ))
        } else {
            parse_inbound_observed(rest)
        };
        #[cfg(not(feature = "codec-frame"))]
        let parsed = parse_inbound_observed(rest);
        // An Init or a Join announcing another protocol version is not read past
        // that byte: see `InboundParseError::ForeignVersion`. It takes the
        // decode-error path from here, so it names nobody, folds nothing and,
        // past the front of the unit, stops the walk. What the decode read of it
        // is kept as one fact, whether it took the whole unit alone: see
        // `crate::foreign_version`.
        let mut foreign_version = None;
        let parsed = parsed.and_then(|(f, n)| match f.announced_version() {
            Some(version) if version != wz_codecs::wire_const::PROTOCOL_VERSION => {
                let whole = pos == front && n == rest.len();
                foreign_version = foreign_version_message(&f, version, whole);
                Err(InboundParseError::ForeignVersion { version })
            }
            _ => Ok((f, n)),
        });
        let (frame, consumed) = match parsed {
            Ok((f, n)) => (Ok(f), n),
            Err(e) => (Err(e), 0),
        };
        // R311y631 — A MESSAGE THAT CANNOT BE MEASURED CANNOT BE LOCATED, and a
        // record whose position is unknown is not evidence.
        //
        // Past the front of the unit, `consumed == 0` says the walk does not
        // know where this candidate starts or ends: either the decode failed,
        // or the MID carries no length this build can skip. The bytes are
        // counted as unaccounted-for and the walk stops. It does NOT emit a
        // record for them, because the only reason the walk is standing here is
        // that the PREVIOUS message claimed to end here — and if that claim was
        // wrong, everything read from this offset is manufactured. A scouting
        // HELLO read on a transport flow is the fixture that proves it:
        // `S_MID_HELLO` and `T_MID_OPEN` are both `0x02`, the Open body decodes
        // off the front of a Hello, and the locator list behind it would
        // otherwise be reported as a second transport message that nobody sent.
        //
        // At the FRONT of the unit the record IS emitted, error and all: there
        // the offset is not in question — the caller handed these bytes over as
        // one framing unit — so an undecodable datagram still reports the
        // decode error rather than vanishing.
        if consumed == 0 && pos > front {
            judge.count_unaccounted(seat, rest.len() as u64);
            unaccounted = true;
            break;
        }
        let inadmissible = frame.as_ref().is_ok_and(|f| inadmissible_on(handshake, f));
        if let Ok(ref f) = frame {
            if !inadmissible {
                judge.fold(direction, f);
            }
        }
        // R311y609 (C12) — an inadmissible message is not folded, and it is not
        // NUMBERED either: an INIT on a multicast link carries no SN, and a data
        // frame that reaches here has one whatever the link is.
        #[cfg(feature = "codec-frame")]
        let sn_verdict = judge.track_sn(direction, batch_index, &frame);
        let carried = carried_of(judge, direction, batch_index, &frame);
        // A Frame read as the tail of its unit ends where the batch's next transport message
        // begins: a second Frame header, behind which the sender put a message of the other
        // reliability. The Frame keeps the payload before it, and the walk reads the rest as
        // that message.
        let (frame, consumed) = end_frame_at_next_message(frame, consumed, &carried);
        batch_failed |= frame_fails_its_batch(&frame, &carried);
        // R311y630 — the per-frame verdict and the counter bump that goes with
        // it, in ONE place because both ingestion paths need both and a fact
        // recorded at one site and counted at another is how the two drift.
        let undefined_mandatory_ext = match frame
            .as_ref()
            .map(|frame| frame.ext_admission(crate::ext_admit::ChainRules::BUILD))
        {
            Ok(crate::ext_admit::ExtAdmission::UnknownMandatory { eid }) => {
                judge.count_undefined_mandatory_ext(seat);
                Some(eid)
            }
            _ => None,
        };
        // A decompressed message's payload sits in a buffer this reader made,
        // so it has no offset on the wire to hand out.
        let batch_offset = if decompressed {
            None
        } else {
            batch_offset_of(&frame, consumed)
        };
        let own = if decompressed {
            let end = if consumed == 0 {
                unit.len()
            } else {
                pos.saturating_add(consumed)
            };
            unit.get(pos..end).map(<[u8]>::to_vec)
        } else {
            None
        };
        // THIS message's instant: the packet that carried ITS first byte, the
        // byte its row's `first_byte` names. A batch can span packets, so the
        // unit's front is not enough; a decompressed message sits in a buffer
        // this reader made and has no wire byte to ask about, so it takes the
        // unit's.
        let instant = if decompressed {
            unit_instant
        } else {
            judge.instant_of(prefix_width.saturating_add(pos))
        };
        judge.note_last_seen(seat, instant);
        out.push(PassiveFrame {
            direction,
            stream_offset: offset,
            offset_space,
            batch_index,
            unit_offset: pos,
            unit_len: unit.len().saturating_add(unread),
            wire_end,
            batch_offset,
            undefined_mandatory_ext,
            names_no_zid: frame.as_ref().is_ok_and(|f| f.names_no_zid().is_some()),
            prefix_width,
            frame,
            context: *judge.context(),
            exceeds_negotiated_batch,
            body: Body::Held,
            payload_unread: 0,
            carried,
            inadmissible_on_link: inadmissible,
            #[cfg(feature = "codec-frame")]
            sn_verdict,
            resync: resync.take(),
            observed_at_ms: instant.map(|ns| ns / NANOS_PER_MILLI),
            observed_at_ns: instant,
            reserved_header_bits: reserved,
            decompressed: own,
            // Stamped below once the walk has ended.
            unit_read_whole: false,
            foreign_version,
        });
        batch_index = batch_index.saturating_add(1);
        if consumed == 0 {
            // Front of the unit, and unmeasurable: the record above is the
            // verdict on the whole unit, and the bytes behind it are still
            // unaccounted for. Counting them is what makes an undecodable
            // datagram say how much it could not explain.
            judge.count_unaccounted(seat, rest.len() as u64);
            unaccounted = true;
            break;
        }
        pos = pos.saturating_add(consumed);
    }
    // Whether the unit was read whole is known only once its walk has ended.
    let whole = !unaccounted && !batch_failed && out.iter().all(|f| f.frame.is_ok());
    for frame in &mut out {
        frame.unit_read_whole = whole;
    }
    // A unit with a handshake message in it was sent before the batch size was
    // agreed, so it is not bound by it; one that did not read whole may not be
    // a unit.
    let handshake_unit = out
        .iter()
        .any(|f| f.frame.as_ref().is_ok_and(is_handshake_message));
    if whole && !handshake_unit {
        let largest_sn = out
            .iter()
            .filter_map(|f| f.frame.as_ref().ok().and_then(frame_sn))
            .max();
        judge.note_unit_extent(seat, wire_len, largest_sn);
    }
    out
}

/// The sequence number a message carries, which only a `Frame` and a
/// `Fragment` do.
fn frame_sn(frame: &InboundFrame) -> Option<u64> {
    match frame {
        #[cfg(feature = "codec-frame")]
        InboundFrame::Frame { sn, .. } => Some(*sn),
        #[cfg(all(feature = "codec-frame", feature = "reassembly"))]
        InboundFrame::Fragment { sn, .. } => Some(*sn),
        _ => None,
    }
}

/// R311y583 (A2) — take one decoded transport frame the rest of the way: the
/// batch of network messages a `Frame` (or a completed chain) carries.
///
/// Runs AFTER the fold, so the context in force is the one for this frame
/// rather than the one before it. That ordering is load-bearing in exactly one
/// place and it is a real capture: the Open that establishes a compressed
/// session is itself uncompressed, and the first frame after it is not.
///
/// No decompression HERE. The whole BATCH is wrapped, header byte first, and it
/// is unwrapped before any transport message is read — see
/// [`FlowContext::batch_header_active`] and [`decompress_unit`]. A payload
/// reaching this function is therefore already plain.
fn carried_of(
    judge: &mut dyn UnitJudge,
    direction: Direction,
    index: usize,
    frame: &Result<InboundFrame, InboundParseError>,
) -> Carried {
    #[cfg(not(feature = "reassembly"))]
    let _ = index;
    let Ok(f) = frame else {
        return Carried::Nothing;
    };
    match f {
        InboundFrame::Network { payload } => {
            let b = parse_lowlatency_payload_best_effort(payload);
            judge.batch_read(direction, &b);
            Carried::Batch(b)
        }
        InboundFrame::Frame { payload, .. } => {
            let b = parse_frame_payload_best_effort(payload);
            judge.batch_read(direction, &b);
            Carried::Batch(b)
        }
        #[cfg(feature = "reassembly")]
        InboundFrame::Fragment {
            reliable,
            sn,
            more,
            payload,
            priority,
            markers,
            ..
        } => {
            let FragmentReading { fate, displaced } = judge.fragment(
                direction,
                index,
                FragmentView {
                    reliable: *reliable,
                    sn: *sn,
                    more: *more,
                    payload,
                    priority: *priority,
                    markers: *markers,
                },
            );
            match fate {
                FragmentFate::Joined(bytes) => {
                    let b = crate::network_message::parse_reassembled_payload_best_effort(&bytes);
                    judge.batch_read(direction, &b);
                    // R2706 — the buffer travels WITH the parse, as the referent
                    // of `b.spans`.
                    Carried::Reassembled {
                        batch: b,
                        joined: bytes,
                        displaced,
                    }
                }
                // The router ends a chain `Unresolvable` only on a continuation
                // of the chain open on its key, and a continuation displaces no
                // other chain.
                FragmentFate::WithoutResolution => Carried::FragmentWithoutResolution,
                FragmentFate::Pending(outcome) => Carried::Fragment { outcome, displaced },
            }
        }
        _ => Carried::Nothing,
    }
}

/// Cut a `Frame` at the transport message its records ended at
/// ([`BatchParse::next_message_at`]): the `Frame` keeps the payload before it,
/// and consumes that much less of its unit, so the walk's next step reads the
/// message. Any other message, and a `Frame` whose records reach the end of the
/// unit, is returned as it was.
///
/// Upstream reads a batch the same way: a `Frame`'s reader rewinds the message
/// it cannot read as a network one, and the batch's loop reads that message as
/// a transport message (`commons/zenoh-codec/src/transport/frame.rs` @
/// `reader.rewind(mark);`, `io/zenoh-transport/src/unicast/universal/rx.rs` @
/// `while !batch.is_empty() {`).
fn end_frame_at_next_message(
    mut frame: Result<InboundFrame, InboundParseError>,
    mut consumed: usize,
    carried: &Carried,
) -> (Result<InboundFrame, InboundParseError>, usize) {
    let Carried::Batch(BatchParse {
        next_message_at: Some(end),
        ..
    }) = carried
    else {
        return (frame, consumed);
    };
    if let Ok(InboundFrame::Frame { payload, .. }) = &mut frame {
        if let Some(kept) = payload.subslice(0..*end) {
            // `end` is inside the payload, which the message's bytes hold.
            consumed = consumed.saturating_sub(payload.len().saturating_sub(*end));
            *payload = kept;
        }
    }
    (frame, consumed)
}

/// Whether `frame` is a `Frame` whose records, as `carried` holds them, fail
/// the batch they were read from ([`BatchParse::fails_the_frames_batch`]).
/// Upstream drops such a batch, so the unit it came in does not read whole,
/// whatever was read of it before the failing record.
fn frame_fails_its_batch(
    frame: &Result<InboundFrame, InboundParseError>,
    carried: &Carried,
) -> bool {
    matches!(frame, Ok(InboundFrame::Frame { .. }))
        && matches!(carried, Carried::Batch(b) if b.fails_the_frames_batch())
}

/// R311y645 (§1.1n / §4.37) — where a `Frame`'s payload begins within the
/// message, when the bytes of that payload are the wire's own.
///
/// The length is not re-derived from the layout: the payload is the message's
/// TAIL, so everything ahead of it — the header, the sn and the Z-gated ext
/// chain — is exactly the difference between what the decode consumed and what
/// it kept. A reader that re-walked the header instead would be a second
/// opinion on a length this walk already measured, and the two could disagree.
///
/// A message decompressed out of an lz4 batch never reaches here: its caller
/// answers `None` for it, because its offsets index a buffer this reader made
/// (see [`PassiveFrame::decompressed`]).
fn batch_offset_of(
    frame: &Result<InboundFrame, InboundParseError>,
    consumed: usize,
) -> Option<usize> {
    if matches!(frame, Ok(InboundFrame::Network { .. })) {
        return Some(0);
    }
    let Ok(InboundFrame::Frame { payload, .. }) = frame else {
        return None;
    };
    consumed.checked_sub(payload.len())
}

/// What one message of a unit needs from its first reading to be read again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageFacts {
    /// Where the message starts in the unit it was read out of
    /// ([`PassiveFrame::unit_offset`]).
    pub unit_offset: usize,
    /// The capture instant of its first byte ([`PassiveFrame::observed_at_ns`]).
    pub observed_at_ns: Option<u64>,
    /// Its SN verdict ([`PassiveFrame::sn_verdict`]).
    #[cfg(feature = "codec-frame")]
    pub sn_verdict: Option<SnVerdict>,
    /// What it came to, when it is a `Fragment`.
    #[cfg(feature = "reassembly")]
    pub fragment: Option<FragmentFate>,
    /// The other open chain it ended, when it is a `Fragment` that ended one
    /// (the `displaced` of [`Carried::Fragment`] and [`Carried::Reassembled`]).
    #[cfg(feature = "reassembly")]
    pub displaced: Option<DisplacedChain>,
}

/// What a unit's first reading knew that its bytes do not say: the input of
/// [`redecode_unit`] beside the bytes.
///
/// Every field is read off the rows the first reading produced, plus the
/// context in force at the unit's front. Nothing here is a second computation
/// of something the walk computes; it is the walk's own answer, kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitFacts {
    /// The context in force before the unit's first message was folded.
    pub start: FlowContext,
    /// The resynchronisation the unit's first record carried.
    pub resync: Option<StreamResync>,
    /// The instant of the unit's first byte, where a record carries it.
    pub unit_instant: Option<u64>,
    /// One entry per record of the unit, in order.
    pub messages: Vec<MessageFacts>,
}

impl UnitFacts {
    /// The facts of the unit whose records are `frames`, read in the context
    /// `start`.
    ///
    /// `frames` must be ALL the records of one unit, in order. They need not
    /// sit together in their holder: a stream unit's later records wait in the
    /// session until their direction is asked again, so the other direction's
    /// records can fall between them in a list.
    pub fn of<'a>(start: FlowContext, frames: impl IntoIterator<Item = &'a PassiveFrame>) -> Self {
        let frames: Vec<&PassiveFrame> = frames.into_iter().collect();
        let first = frames.first();
        Self {
            start,
            resync: first.and_then(|f| f.resync),
            unit_instant: first.and_then(|f| f.observed_at_ns),
            messages: frames.iter().map(|f| MessageFacts::of(f)).collect(),
        }
    }
}

impl MessageFacts {
    /// What `frame`'s first reading knew that its unit's bytes do not say.
    pub fn of(frame: &PassiveFrame) -> Self {
        Self {
            unit_offset: frame.unit_offset,
            observed_at_ns: frame.observed_at_ns,
            #[cfg(feature = "codec-frame")]
            sn_verdict: frame.sn_verdict,
            #[cfg(feature = "reassembly")]
            fragment: match &frame.carried {
                Carried::Reassembled { joined, .. } => Some(FragmentFate::Joined(joined.clone())),
                Carried::FragmentWithoutResolution => Some(FragmentFate::WithoutResolution),
                Carried::Fragment { outcome, .. } => Some(FragmentFate::Pending(*outcome)),
                _ => None,
            },
            #[cfg(feature = "reassembly")]
            displaced: frame.carried.displaced(),
        }
    }
}

/// [`redecode_unit`]'s judge: the first reading's answers, replayed.
struct Recorded {
    context: FlowContext,
    prefix_width: usize,
    /// The first reading's answers. A completed message's bytes are taken out of
    /// them as the walk asks for them.
    facts: UnitFacts,
    /// Set when the walk asked for an answer `facts` does not hold, which says
    /// the facts are not this unit's.
    unanswered: bool,
}

impl UnitJudge for Recorded {
    fn context(&mut self) -> &mut FlowContext {
        &mut self.context
    }

    fn instant_of(&self, from_unit_start: usize) -> Option<u64> {
        // The walk asks for the unit's front and for each message's first byte;
        // a message's answer is the one its record carried.
        self.facts
            .messages
            .iter()
            .find(|m| self.prefix_width.saturating_add(m.unit_offset) == from_unit_start)
            .map_or(self.facts.unit_instant, |m| m.observed_at_ns)
    }

    fn fold(&mut self, direction: Direction, frame: &InboundFrame) {
        self.context.fold_frame(direction, frame);
    }

    fn track_sn(
        &mut self,
        _direction: Direction,
        index: usize,
        _frame: &Result<InboundFrame, InboundParseError>,
    ) -> Option<SnVerdict> {
        #[cfg(feature = "codec-frame")]
        let verdict = self.facts.messages.get(index).and_then(|m| m.sn_verdict);
        #[cfg(not(feature = "codec-frame"))]
        let verdict = {
            let _ = index;
            None
        };
        verdict
    }

    #[cfg(feature = "reassembly")]
    fn fragment(
        &mut self,
        _direction: Direction,
        index: usize,
        _fragment: FragmentView<'_>,
    ) -> FragmentReading {
        match self.facts.messages.get_mut(index).and_then(|m| {
            m.fragment.take().map(|fate| FragmentReading {
                fate,
                displaced: m.displaced,
            })
        }) {
            Some(reading) => reading,
            None => {
                // The walk read a fragment where the first reading recorded
                // none. The value stands in so the walk can end; the result is
                // refused (see `redecode_unit`).
                self.unanswered = true;
                FragmentReading {
                    fate: FragmentFate::WithoutResolution,
                    displaced: None,
                }
            }
        }
    }

    fn batch_read(&mut self, _direction: Direction, _batch: &BatchParse) {}

    fn note_last_seen(&mut self, _seat: usize, _instant: Option<u64>) {}

    fn count_batch_header_unit(&mut self, _seat: usize, _headed: bool) {}

    fn note_unit_extent(&mut self, _seat: usize, _wire_len: usize, _largest_sn: Option<u64>) {}

    fn count_unaccounted(&mut self, _seat: usize, _bytes: u64) {}

    fn count_reserved_header(&mut self, _seat: usize) {}

    fn count_undefined_mandatory_ext(&mut self, _seat: usize) {}
}

/// Read one framing unit AGAIN, from its bytes and the facts its first reading
/// kept, and produce the records that reading produced.
///
/// The second half of the two-pass dissection in `docs/dissect-row-index.md`:
/// the walk is the same function the first reading ran (`walk_unit`), and
/// only the answers it cannot work out from `input` alone come from `facts`. A
/// holder of rows may therefore keep the unit's coordinates and `facts` and let
/// the decoded records go.
///
/// # Errors
///
/// [`RedecodeError`] when `facts` are not this unit's: the walk produced a
/// different number of records, or asked for a fragment's fate the facts do
/// not hold. Records read with answers that were not the first reading's are
/// not handed back.
pub fn redecode_unit(
    input: UnitInput<'_>,
    facts: &UnitFacts,
) -> Result<Vec<PassiveFrame>, RedecodeError> {
    redecode_unit_with(input, facts.clone(), 0)
}

/// [`redecode_unit`] with the facts handed over, whose joined messages the
/// records then own, and of a unit that goes on for `unread` bytes past
/// `input`'s, inside its last payload.
pub(crate) fn redecode_unit_with(
    input: UnitInput<'_>,
    facts: UnitFacts,
    unread: usize,
) -> Result<Vec<PassiveFrame>, RedecodeError> {
    let messages = facts.messages.len();
    let resync = facts.resync;
    let mut judge = Recorded {
        context: facts.start,
        prefix_width: input.prefix_width,
        facts,
        unanswered: false,
    };
    let frames = walk_unit(&mut judge, input, resync, unread);
    if judge.unanswered || frames.len() != messages {
        return Err(RedecodeError {
            records: frames.len(),
            facts: messages,
        });
    }
    Ok(frames)
}

/// The plain bytes of a unit whose rows say it is an lz4 batch, `None` when it
/// does not open.
pub(crate) fn open_unit(wire: &[u8]) -> Option<Vec<u8>> {
    decompress_unit(wire)
}

/// The piece the `Fragment` at `at` of a unit's plain bytes carries, `None`
/// when no `Fragment` stands there.
#[cfg(feature = "reassembly")]
pub(crate) fn piece_at(unit: &[u8], at: usize) -> Option<&[u8]> {
    crate::inbound::fragment_piece(unit.get(at..)?)
}

/// [`redecode_unit`] was handed facts that are not the unit's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RedecodeError {
    /// Records the walk produced.
    pub records: usize,
    /// Records the facts describe.
    pub facts: usize,
}

/// R311y609 — read a length prefix of `width` bytes at `at`.
///
/// The caller has already checked that `buf` holds them; a shared reader
/// because the resynchronisation scan must read prefixes exactly the way
/// [`PassiveSession::next_frame`] does, and a second copy of the width match
/// is a second place for the two to disagree.
fn read_prefix(buf: &[u8], at: usize, width: usize) -> usize {
    // A prefix the buffer does not hold reads as 0, which every caller refuses.
    let rest = buf.get(at..).unwrap_or_default();
    match width {
        PREFIX_WIDTH_LOWLATENCY => rest
            .first_chunk::<4>()
            .map_or(0, |word| u32::from_le_bytes(*word) as usize),
        _ => rest
            .first_chunk::<2>()
            .map_or(0, |word| usize::from(u16::from_le_bytes(*word))),
    }
}

/// R311y609 — how one candidate frame in a resynchronisation chain came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Candidate {
    /// The bytes at this offset cannot be a frame, whatever arrives later.
    /// The scan may advance past this offset for good.
    Refuted,
    /// Consistent so far, and it ends at this absolute buffer index.
    Framed(usize),
    /// Not enough bytes to say, and `needed` is the buffer length at which it
    /// could be judged again.
    ///
    /// The number is carried rather than discarded because it is what keeps
    /// the scan affordable: no verdict anywhere in the buffer can change until
    /// the buffer reaches the SMALLEST `needed` among the unresolved
    /// candidates, so the whole walk is skipped until then.
    Short { needed: usize },
}

/// R311y609 — test the bytes at `at` as one framed transport message.
///
/// A batch of no message is refuted: it is two zero bytes, and a run of zeros in
/// a payload would confirm a boundary at every offset. A scan that meets one
/// resumes after it.
fn candidate_at(buf: &[u8], at: usize, width: usize, headed: bool) -> Candidate {
    // Offsets into one buffer: the sums do not saturate.
    let head_end = at.saturating_add(width);
    if buf.len() < head_end {
        return Candidate::Short { needed: head_end };
    }
    let len = read_prefix(buf, at, width);
    if len == 0 || len > MAX_FRAME_PAYLOAD {
        return Candidate::Refuted;
    }
    // A headed unit opens with the BatchHeader, whose one defined bit is
    // compression: the boundary `read_unit` accepts on a headed stream.
    let Some(&header) = buf.get(head_end) else {
        return Candidate::Short {
            needed: head_end.saturating_add(1),
        };
    };
    let credible = if headed {
        header & !BATCH_HEADER_COMPRESSION == 0
    } else {
        wz_codecs::wire_const::is_credible_transport_header(header)
    };
    if !credible {
        return Candidate::Refuted;
    }
    let end = head_end.saturating_add(len);
    if buf.len() < end {
        return Candidate::Short { needed: end };
    }
    Candidate::Framed(end)
}

/// R311y609 — how far past a desynchronisation the true boundary can hide.
///
/// Every transport frame is at most [`MAX_FRAME_PAYLOAD`] plus its prefix, so
/// ANY window of that many consecutive received bytes contains at least one
/// real frame boundary. That makes the window a guarantee rather than a
/// heuristic: a scan that crosses it without confirming anything has not been
/// unlucky, it has been looking at bytes whose framing it cannot recover.
pub const RESYNC_SCAN_WINDOW: usize = MAX_FRAME_PAYLOAD + PREFIX_WIDTH_LOWLATENCY;

impl DirectionStream {
    /// Hand back the buffer's capacity past twice what it holds now. A caller
    /// that pushes a whole recovered stream at once (a decrypted TLS flow) grows
    /// the buffer to it, and draining the frames out of it leaves the capacity,
    /// which no row reads. As the TCP stream's kept bytes do (R3358).
    fn give_back_capacity(&mut self) {
        let held = self.buf.len();
        if self.buf.capacity() > held.saturating_mul(2).saturating_add(4096) {
            self.buf
                .shrink_to(held.saturating_add(held / 4).saturating_add(4096));
        }
    }

    /// R311y609 — judge this direction desynchronised and start a scan.
    ///
    /// Consumes NOTHING. That is the load-bearing part: the scan begins at the
    /// suspect boundary itself, so a boundary hiding one byte later is found,
    /// and the frame offsets a consumer sees stay monotonic — a reader that
    /// had swallowed the suspect frame first would either lose up to 64 KiB of
    /// real bytes to a bogus length or have to report offsets that go
    /// backwards.
    fn desynchronise(&mut self, reason: DesyncReason) -> PassiveStall {
        let at_offset = self.consumed;
        // A hole the source reported is known, not inferred, and says nothing
        // about whether these bytes frame.
        if self.first_framing.is_none() && !matches!(reason, DesyncReason::CaptureGap { .. }) {
            self.first_framing = Some(false);
        }
        if self.desync.is_none() {
            self.accounting.desyncs = self.accounting.desyncs.saturating_add(1);
            self.desync = Some(DesyncState {
                at_offset,
                reason,
                scan_cursor: 0,
                rescan_at: 0,
            });
        }
        PassiveStall::Desynchronised {
            stream_offset: at_offset,
            reason,
        }
    }

    /// R311y609 — look for a boundary `depth` chained frames agree on.
    ///
    /// Returns the recovery on success, having dropped the skipped bytes and
    /// cleared the desynchronised state. `None` means "not yet" — either the
    /// scan has no confirmable boundary in the bytes it holds, or `depth` is 0
    /// and recovery is switched off.
    ///
    /// # Why it does not stop at the first unresolved candidate
    ///
    /// It did, in the first version of this function, and the measurement is
    /// what caught it: `a_resync_scan_over_random_bytes` accepted a boundary
    /// in 0 of 400 noise buffers AT EVERY DEPTH, which is not a scan
    /// discriminating — it is a scan that never ran. A 2-byte prefix read off
    /// arbitrary bytes claims ~32 KiB on average, so nearly every candidate is
    /// short of data, and stopping on the first of them parked the cursor at
    /// the desynchronisation point forever. Real payload bytes do the same
    /// thing for the same reason.
    ///
    /// So an unresolved candidate no longer blocks the ones after it.
    /// CONFIRMED EVIDENCE BEATS UNRESOLVED POSSIBILITY: the scan may accept a
    /// later boundary while an earlier one is still unproven, and what makes
    /// that honest rather than sloppy is that [`StreamResync::skipped`] says
    /// how much it stepped over. The cursor still advances only across a
    /// CONTIGUOUS refuted prefix, so no offset is abandoned unexamined.
    ///
    /// # Headed or not, one chain one reading
    ///
    /// `modes` are the readings a boundary may be in, the direction's current
    /// one first: `false` opens with a message header, `true` with a
    /// `BatchHeader`. A chain is confirmed in ONE of them, because a sender
    /// writes every unit of a direction the same way; a chain that mixed them
    /// would be accepting twice as many bytes as boundaries for nothing. Both
    /// are offered only where no Init was seen, so that the header is not
    /// known; the reading of the chain that confirmed is handed back, and is
    /// the direction's reading from the resumed offset on.
    fn try_resync(
        &mut self,
        width: usize,
        depth: usize,
        modes: &[bool],
    ) -> Option<(StreamResync, bool)> {
        let state = self.desync?;
        if depth == 0 {
            return None;
        }
        // Nothing anywhere in the buffer can change verdict until it reaches
        // the smallest length some unresolved candidate was waiting for.
        // Without this the whole buffer is re-walked on every pushed segment.
        if self.buf.len() < state.rescan_at {
            return None;
        }
        let mut cursor = state.scan_cursor;
        let mut rescan_at = usize::MAX;
        let mut accepted = None;
        let mut candidate = cursor;
        let buf = &self.buf;
        let chain = |start: usize, headed: bool| -> Candidate {
            let mut at = start;
            let mut confirmed = 0usize;
            loop {
                if confirmed == depth {
                    break Candidate::Framed(at);
                }
                match candidate_at(buf, at, width, headed) {
                    Candidate::Framed(next) => {
                        at = next;
                        confirmed = confirmed.saturating_add(1);
                    }
                    other => break other,
                }
            }
        };
        while candidate < buf.len() {
            let mut refuted = true;
            for &headed in modes {
                match chain(candidate, headed) {
                    Candidate::Framed(_) => {
                        accepted = Some((candidate, headed));
                        break;
                    }
                    // Refuted for good in this reading — the bytes cannot
                    // change.
                    Candidate::Refuted => {}
                    // Unresolved. Remember when it could be judged again, and
                    // keep looking at the offsets after it.
                    Candidate::Short { needed } => {
                        refuted = false;
                        rescan_at = rescan_at.min(needed);
                    }
                }
            }
            if accepted.is_some() {
                break;
            }
            // The cursor follows only while the refutations, in every reading,
            // are contiguous from it.
            // Both stay below the buffer's length, so neither step wraps.
            if refuted && candidate == cursor {
                cursor = cursor.saturating_add(1);
            }
            candidate = candidate.saturating_add(1);
        }
        let Some((offset, headed)) = accepted else {
            // Nothing unresolved means nothing to wait FOR: only a longer
            // buffer can change the answer.
            let rescan_at = if rescan_at == usize::MAX {
                self.buf.len().saturating_add(1)
            } else {
                rescan_at
            };
            // The window is a GUARANTEE, not a budget: any run of
            // `RESYNC_SCAN_WINDOW` received bytes holds at least one true
            // frame boundary. Having examined that many without confirming
            // one, this reader cannot recover the framing of those bytes, so
            // it drops them — bounded memory, and the skip stays visible in
            // the accounting because `skipped` is measured off `consumed`.
            // Nothing is dropped while the cursor is within the window.
            let drop = cursor.saturating_sub(RESYNC_SCAN_WINDOW);
            if drop > 0 {
                self.buf.drain(..drop);
                self.consumed = self.consumed.saturating_add(drop);
            }
            if let Some(state) = self.desync.as_mut() {
                state.scan_cursor = cursor.saturating_sub(drop);
                state.rescan_at = rescan_at.saturating_sub(drop);
            }
            return None;
        };
        self.buf.drain(..offset);
        self.consumed = self.consumed.saturating_add(offset);
        self.desync = None;
        self.accounting.recoveries = self.accounting.recoveries.saturating_add(1);
        // The desynchronisation was judged at or before what is consumed now.
        let skipped = self.consumed.saturating_sub(state.at_offset);
        self.accounting.skipped_bytes =
            self.accounting.skipped_bytes.saturating_add(skipped as u64);
        Some((
            StreamResync {
                desync_offset: state.at_offset,
                reason: state.reason,
                resumed_offset: self.consumed,
                skipped,
                confirmed: depth,
            },
            headed,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbound::parse_inbound;
    use alloc::vec;

    /// A session is small in EVERY build, so it can be built and moved on an
    /// ordinary thread's stack. Measured before [`PassiveRouter`]: about half a
    /// mebibyte once `bounded-heapless` turned each chain slot into an inline
    /// 64 KiB array, and a debug build overflowed a 4 MiB stack constructing
    /// one. The bound is generous on purpose; what it refuses is a slot's
    /// worth of inline staging coming back.
    #[test]
    fn a_session_is_small_in_every_build() {
        let size = core::mem::size_of::<PassiveSession>();
        assert!(size < 64 * 1024, "PassiveSession is {size} bytes");
    }

    /// A handshake message whose chain repeats the shared-memory extension says the encoding of
    /// its last entry, in either order; a chain without it says none. Turned red by a reader that
    /// keeps the first entry.
    #[test]
    fn a_repeated_shm_extension_is_read_by_its_last_entry() {
        let entry = |header: u8| ExtEntryOwned {
            header,
            ..Default::default()
        };
        let z64 = entry(crate::ext_header::EXT_ENC_Z64 | est_ext::SHM);
        let zbuf = entry(crate::ext_header::EXT_ENC_ZBUF | est_ext::SHM);
        assert_eq!(
            ShmHandshake::extension(&[z64.clone(), zbuf.clone()]),
            Some(ShmExtEncoding::ZBuf)
        );
        assert_eq!(
            ShmHandshake::extension(&[zbuf, z64]),
            Some(ShmExtEncoding::Z64)
        );
        assert_eq!(ShmHandshake::extension(&[]), None);
    }

    /// A unit is counted in exactly one class, with its own bytes, and the
    /// total is the sum of the three.
    #[test]
    fn a_unit_is_counted_in_exactly_one_reading_class() {
        let mut e = ReadingEvidence::default();
        e.observe(UnitReading::Explained, 10);
        e.observe(UnitReading::Explained, 5);
        e.observe(UnitReading::Residual, 7);
        e.observe(UnitReading::Undecoded, 3);
        assert_eq!(
            e.explained,
            UnitTally {
                units: 2,
                bytes: 15
            }
        );
        assert_eq!(e.residual, UnitTally { units: 1, bytes: 7 });
        assert_eq!(e.undecoded, UnitTally { units: 1, bytes: 3 });
        assert_eq!(e.units(), 4);
    }

    /// Evidence from several flows adds class by class, and neither wraps nor
    /// panics at the top of the range.
    #[test]
    fn reading_evidence_adds_class_by_class_and_saturates() {
        let mut a = ReadingEvidence::default();
        a.observe(UnitReading::Explained, 4);
        let mut b = ReadingEvidence::default();
        b.observe(UnitReading::Explained, 6);
        b.observe(UnitReading::Undecoded, 1);
        let sum = a.and(b);
        assert_eq!(
            sum.explained,
            UnitTally {
                units: 2,
                bytes: 10
            }
        );
        assert_eq!(sum.residual, UnitTally::default());
        assert_eq!(sum.undecoded, UnitTally { units: 1, bytes: 1 });

        let full = ReadingEvidence {
            explained: UnitTally {
                units: u64::MAX,
                bytes: u64::MAX,
            },
            ..ReadingEvidence::default()
        };
        assert_eq!(full.and(a).explained.units, u64::MAX);
        assert_eq!(full.units(), u64::MAX);
    }

    /// A scouting datagram is a unit of one message: its decode and whether the
    /// message took the whole datagram say how it read, and a datagram whose
    /// decode failed is `Undecoded` however much of it there is.
    #[test]
    fn a_scouting_datagram_reads_by_its_decode_and_its_extent() {
        let ok: Result<(), InboundParseError> = Ok(());
        let err: Result<(), InboundParseError> =
            Err(InboundParseError::ForeignVersion { version: 8 });
        assert_eq!(UnitReading::of_scouting(&ok, true), UnitReading::Explained);
        assert_eq!(UnitReading::of_scouting(&ok, false), UnitReading::Residual);
        assert_eq!(UnitReading::of_scouting(&err, true), UnitReading::Undecoded);
        assert_eq!(
            UnitReading::of_scouting(&err, false),
            UnitReading::Undecoded
        );
    }

    /// An empty slice of records is not a unit: nothing is counted for it.
    #[test]
    fn no_records_is_no_unit() {
        assert_eq!(UnitReading::of_frames(&[]), None);
        let mut e = ReadingEvidence::default();
        e.observe_frames(&[]);
        assert_eq!(e, ReadingEvidence::default());
    }

    /// R311y631 (§1.2b) — the ONE message a unit was expected to hold.
    ///
    /// Asserting the length here rather than indexing `[0]` is what keeps a
    /// single-message expectation honest: a walk that started reporting extra
    /// records would otherwise be invisible to every caller of this helper.
    fn sole(frames: Vec<PassiveFrame>) -> PassiveFrame {
        assert_eq!(
            frames.len(),
            1,
            "expected one message in this framing unit, got {}: {:?}",
            frames.len(),
            frames.iter().map(|f| &f.frame).collect::<Vec<_>>()
        );
        frames.into_iter().next().expect("length asserted above")
    }

    /// Frame `body` the way a stream link would, at `width` bytes of LE
    /// length prefix.
    fn framed(body: &[u8], width: usize) -> Vec<u8> {
        let mut out = Vec::new();
        match width {
            PREFIX_WIDTH_LOWLATENCY => out.extend_from_slice(&(body.len() as u32).to_le_bytes()),
            _ => out.extend_from_slice(&(body.len() as u16).to_le_bytes()),
        }
        out.extend_from_slice(body);
        out
    }

    /// A minimal Init wire: header `T_MID_INIT` with the Z bit, an InitBody,
    /// then the ext chain the caller supplies. Built through the production
    /// encoders so the fixture cannot drift from what wz emits.
    fn init_wire(is_ack: bool, exts: Vec<ExtEntryOwned>) -> Vec<u8> {
        init_wire_versioned(is_ack, 0x09, exts)
    }

    /// [`init_wire`], announcing `version`: the one byte that differs between
    /// an InitSyn and an InitAck in the tests that ask which of them the
    /// context reports.
    fn init_wire_versioned(is_ack: bool, version: u8, exts: Vec<ExtEntryOwned>) -> Vec<u8> {
        let mut flags = 0u8;
        if is_ack {
            flags |= wz_codecs::wire_const::FLAG_T_INIT_A;
        }
        if !exts.is_empty() {
            flags |= wz_codecs::wire_const::FLAG_T_Z;
        }
        let mut wire = vec![flags | wz_codecs::wire_const::T_MID_INIT];
        let body = wz_codecs::init_body::InitBody {
            version,
            // `cbyte` = `whatami.to_wire() | ((zid_len - 1) << 4)`
            // (`handshake_encode::init_cbyte`): Peer (0x01) with a 4-byte
            // zid is `0x01 | (3 << 4)` = `0x31`. Getting this wrong makes
            // the decoder read the wrong zid width, which is why it is
            // spelled out rather than guessed.
            cbyte: 0x31,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xAAu8; 4] as &[u8]).unwrap(),
            s: None,
            // The cookie is A-gated on Init: an InitAck carries it, an
            // InitSyn does not (`out/wz-codecs/init_body.rs:103-112`). The
            // fixture keeps it empty; presence, not content, is what the
            // decoder's field walk depends on.
            cookie_len: if is_ack {
                Some(0).into()
            } else {
                Default::default()
            },
            cookie: if is_ack {
                Some(sce_forge_runtime::codec::Bytes::try_from(&[] as &[u8]).unwrap()).into()
            } else {
                Default::default()
            },
        };
        // The S (resolution present) and A (is-ack) discriminators ride the parent
        // header, and the body says both: S by its size group, A by its cookie.
        wire.extend_from_slice(&body.encode_to_vec());
        if !exts.is_empty() {
            wire.extend_from_slice(&crate::ext_chain::encode_ext_chain(&exts));
        }
        wire
    }

    /// R311y583 (A2) — a `T_MID_FRAME` carrying `payload` as its batch.
    fn frame_wire(sn: u64, payload: &[u8]) -> Vec<u8> {
        let mut wire =
            vec![wz_codecs::wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R];
        crate::vle::encode_vle_u64_into(&mut wire, sn);
        wire.extend_from_slice(payload);
        wire
    }

    /// One `T_MID_FRAGMENT`. `more` set means the chain continues.
    #[cfg(feature = "reassembly")]
    fn fragment_wire(sn: u64, more: bool, payload: &[u8]) -> Vec<u8> {
        let mut flags = wz_codecs::wire_const::FLAG_T_FRAGMENT_R;
        if more {
            flags |= wz_codecs::wire_const::FLAG_T_FRAGMENT_M;
        }
        let mut wire = vec![wz_codecs::wire_const::T_MID_FRAGMENT | flags];
        crate::vle::encode_vle_u64_into(&mut wire, sn);
        wire.extend_from_slice(payload);
        wire
    }

    /// One encoded OAM record — a real network message through the real
    /// encoder, so the batch fixture cannot drift from what wz emits.
    fn oam_record(id: u64) -> Vec<u8> {
        wz_codecs::lent::Oam {
            id,
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// Drive a session to Established so the post-handshake contracts are in
    /// force, and return it. `exts` rides BOTH Inits, which is what makes a
    /// capability negotiated rather than merely offered.
    fn established(exts: Vec<ExtEntryOwned>) -> PassiveSession {
        establish(PassiveSession::new(), exts)
    }

    /// The handshake walk, over a session the caller built — so a test that
    /// needs a non-default construction (a reassembly window) drives the SAME
    /// handshake rather than a second copy of it that can drift from this one.
    fn establish(mut s: PassiveSession, exts: Vec<ExtEntryOwned>) -> PassiveSession {
        s.push(Direction::A, &framed(&init_wire(false, exts.clone()), 2));
        s.push(Direction::B, &framed(&init_wire(true, exts), 2));
        s.next_frame(Direction::A).expect("init syn");
        s.next_frame(Direction::B).expect("init ack");
        s.push(Direction::A, &framed(&open_wire(false), 2));
        s.push(Direction::B, &framed(&open_wire(true), 2));
        s.next_frame(Direction::A).expect("open syn");
        s.next_frame(Direction::B).expect("open ack");
        assert_eq!(s.context().phase, SessionPhase::Established);
        s
    }

    fn open_wire(is_ack: bool) -> Vec<u8> {
        open_wire_leased(is_ack, 10_000)
    }

    /// [`open_wire`], announcing `lease` milliseconds: the one number that
    /// differs between the two directions in the tests that ask which sender
    /// said what.
    fn open_wire_leased(is_ack: bool, lease: u64) -> Vec<u8> {
        open_wire_stated(is_ack, lease, 0)
    }

    /// [`open_wire`], announcing `initial_sn` as its ring origin.
    fn open_wire_announcing(is_ack: bool, initial_sn: u64) -> Vec<u8> {
        open_wire_stated(is_ack, 10_000, initial_sn)
    }

    /// An Open announcing `lease` and `initial_sn`.
    fn open_wire_stated(is_ack: bool, lease: u64, initial_sn: u64) -> Vec<u8> {
        let mut flags = 0u8;
        if is_ack {
            flags |= wz_codecs::wire_const::FLAG_T_OPEN_A;
        }
        let mut wire = vec![flags | wz_codecs::wire_const::T_MID_OPEN];
        wire.extend_from_slice(
            &wz_codecs::open_body::OpenBody {
                lease,
                initial_sn,
                // INVERTED against Init: on Open the cookie rides the SYN
                // (`a == 0`), not the ACK (`out/wz-codecs/open_body.rs:67-79`).
                cookie_len: if is_ack {
                    Default::default()
                } else {
                    Some(0).into()
                },
                cookie: if is_ack {
                    Default::default()
                } else {
                    Some(sce_forge_runtime::codec::Bytes::try_from(&[] as &[u8]).unwrap()).into()
                },
            }
            .encode_to_vec(),
        );
        wire
    }

    fn close_wire() -> Vec<u8> {
        let mut w = vec![wz_codecs::wire_const::T_MID_CLOSE];
        w.extend_from_slice(&wz_codecs::close::Close { reason: 0 }.encode_to_vec());
        w
    }

    /// R3054 — each direction reports what ITS sender did: the lease its own
    /// `Open` announced, the instant of the last record it produced, and
    /// whether it carried a `Close`.
    ///
    /// The two directions are driven APART on purpose — different leases,
    /// different instants, a `Close` on one only — because a value read from the
    /// session as a whole, or copied between the two seats, would still satisfy
    /// a fixture where both agree.
    #[test]
    fn each_direction_reports_its_own_lease_last_seen_and_close() {
        let mut s = PassiveSession::new();
        assert_eq!(s.half(Direction::A), HalfFacts::default());
        assert_eq!(s.half(Direction::B), HalfFacts::default());

        s.observe_at(1_000);
        s.push(Direction::A, &framed(&init_wire(false, Vec::new()), 2));
        s.next_frame(Direction::A).expect("init syn");
        s.observe_at(1_500);
        s.push(Direction::B, &framed(&init_wire(true, Vec::new()), 2));
        s.next_frame(Direction::B).expect("init ack");
        assert_eq!(s.half(Direction::A).last_seen_ms, Some(1_000));
        assert_eq!(s.half(Direction::B).last_seen_ms, Some(1_500));
        assert_eq!(s.half(Direction::A).lease_ms, None, "no Open was read yet");

        s.observe_at(2_000);
        s.push(Direction::A, &framed(&open_wire_leased(false, 10_000), 2));
        s.next_frame(Direction::A).expect("open syn");
        s.observe_at(2_500);
        s.push(Direction::B, &framed(&open_wire_leased(true, 20_000), 2));
        s.next_frame(Direction::B).expect("open ack");
        // Both Opens announce 0, and both Inits state the zid `AA AA AA AA`:
        // the derivation is judged, and says what zenoh's value makes of 0.
        let origin = crate::initial_sn::zenoh_initial_sn(
            &[0xAA; 4],
            &[0xAA; 4],
            s.context().sn_mask().expect("the InitAck states the ring"),
        );
        let derivation = Some(if origin == 0 {
            InitialSnDerivation::Derived
        } else {
            InitialSnDerivation::NotDerived
        });
        assert_eq!(
            s.half(Direction::A),
            HalfFacts {
                lease_ms: Some(10_000),
                last_seen_ms: Some(2_000),
                last_seen_ns: Some(2_000_000_000),
                close_seen: false,
                initial_sn: Some(0),
                initial_sn_derivation: derivation,
            }
        );
        assert_eq!(
            s.half(Direction::B),
            HalfFacts {
                lease_ms: Some(20_000),
                last_seen_ms: Some(2_500),
                last_seen_ns: Some(2_500_000_000),
                close_seen: false,
                initial_sn: Some(0),
                initial_sn_derivation: derivation,
            }
        );

        // A Close from B alone: A's half does not move, B's last-seen does.
        s.observe_at(9_000);
        s.push(Direction::B, &framed(&close_wire(), 2));
        s.next_frame(Direction::B).expect("close");
        assert_eq!(
            s.half(Direction::A),
            HalfFacts {
                lease_ms: Some(10_000),
                last_seen_ms: Some(2_000),
                last_seen_ns: Some(2_000_000_000),
                close_seen: false,
                initial_sn: Some(0),
                initial_sn_derivation: derivation,
            },
            "the other direction's half is untouched by a Close"
        );
        assert_eq!(
            s.half(Direction::B),
            HalfFacts {
                lease_ms: Some(20_000),
                last_seen_ms: Some(9_000),
                last_seen_ns: Some(9_000_000_000),
                close_seen: true,
                initial_sn: Some(0),
                initial_sn_derivation: derivation,
            }
        );
    }

    /// The origin a sender announced is judged against zenoh's derivation over
    /// the two zids, the sender's first; a constant 0 is the control.
    #[test]
    fn an_announced_origin_is_judged_against_zenohs_derivation() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&init_wire(false, Vec::new()), 2));
        s.next_frame(Direction::A).expect("init syn");
        assert_eq!(
            s.half(Direction::A).initial_sn_derivation,
            None,
            "nothing to judge before an Open"
        );
        s.push(Direction::B, &framed(&init_wire(true, Vec::new()), 2));
        s.next_frame(Direction::B).expect("init ack");
        let mask = s.context().sn_mask().expect("the InitAck states the ring");
        let derived = crate::initial_sn::zenoh_initial_sn(&[0xAA; 4], &[0xAA; 4], mask);
        // A announces the derived origin; B announces 0 (or, should the
        // derivation be 0 itself, one past it), which is not.
        let other = if derived == 0 { 1 } else { 0 };
        s.push(
            Direction::A,
            &framed(&open_wire_announcing(false, derived), 2),
        );
        s.next_frame(Direction::A).expect("open syn");
        s.push(Direction::B, &framed(&open_wire_announcing(true, other), 2));
        s.next_frame(Direction::B).expect("open ack");
        assert_eq!(s.half(Direction::A).initial_sn, Some(derived));
        assert_eq!(
            s.half(Direction::A).initial_sn_derivation,
            Some(InitialSnDerivation::Derived)
        );
        assert_eq!(s.half(Direction::B).initial_sn, Some(other));
        assert_eq!(
            s.half(Direction::B).initial_sn_derivation,
            Some(InitialSnDerivation::NotDerived)
        );
    }

    /// A session that starts at its Open has no zid to hash, so its origin
    /// is reported and not judged.
    #[test]
    fn an_origin_with_no_init_seen_is_not_judged() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&open_wire_announcing(false, 7), 2));
        let _ = s.next_frame(Direction::A);
        assert_eq!(s.half(Direction::A).initial_sn, Some(7));
        assert_eq!(s.half(Direction::A).initial_sn_derivation, None);
    }

    /// R3054 — a session that was never told the time has no last-seen
    /// instant, which is a different fact from one at epoch: a latency or an
    /// expiry computed from a fabricated zero would be confident and wrong.
    #[test]
    fn a_session_without_a_clock_has_no_last_seen_instant() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&init_wire(false, Vec::new()), 2));
        s.next_frame(Direction::A).expect("init syn");
        assert_eq!(s.half(Direction::A).last_seen_ms, None);

        // Once the clock is supplied the next unit carries it, and the half
        // that was read before it stays unset: no instant is back-filled.
        s.observe_at(700);
        s.push(Direction::B, &framed(&init_wire(true, Vec::new()), 2));
        s.next_frame(Direction::B).expect("init ack");
        assert_eq!(s.half(Direction::B).last_seen_ms, Some(700));
        assert_eq!(s.half(Direction::A).last_seen_ms, None);
    }

    /// A unit is stamped with the instant its SOURCE says its first byte was
    /// captured at, and not with the observer's clock, which is wherever the
    /// last pushed packet left it.
    ///
    /// The observer's clock is set LATE on purpose (9 s) and the source's answer
    /// early (1.23 s): a stamp taken from the clock reads 9 s and fails here,
    /// which is the whole of claim A in one unit. The offset the source is asked
    /// about is asserted too, because an answer to the wrong byte would pass a
    /// test that ignored the question.
    #[test]
    fn a_unit_is_stamped_with_its_first_bytes_instant_and_not_the_observers_clock() {
        let mut s = PassiveSession::new();
        s.observe_at_nanos(9_000_000_123);
        let unit = framed(&init_wire(false, Vec::new()), 2);
        s.push(Direction::A, &unit);
        let asked = core::cell::Cell::new(usize::MAX);
        let f = s
            .next_frame_with(Direction::A, &|offset| {
                asked.set(offset);
                Some(1_234_567_891)
            })
            .expect("init syn");
        assert_eq!(
            asked.get(),
            PREFIX_WIDTH_UNIVERSAL,
            "asked about the message's first byte: past the length prefix, at the unit's start"
        );
        assert_eq!(f.observed_at_ns, Some(1_234_567_891));
        assert_eq!(
            f.observed_at_ms,
            Some(1_234),
            "the millisecond reading, rounded down"
        );
        assert_eq!(s.half(Direction::A).last_seen_ns, Some(1_234_567_891));
        assert_eq!(s.half(Direction::A).last_seen_ms, Some(1_234));
        assert_eq!(
            s.observed_at_nanos(),
            Some(9_000_000_123),
            "reading a unit's instant off the source does not move the observer's clock"
        );

        // The CONTROL: the same unit through plain `next_frame` takes the
        // observer's clock, as it always has.
        let mut plain = PassiveSession::new();
        plain.observe_at_nanos(9_000_000_123);
        plain.push(Direction::A, &unit);
        let g = plain.next_frame(Direction::A).expect("init syn");
        assert_eq!(g.observed_at_ns, Some(9_000_000_123));
        assert_eq!(g.observed_at_ms, Some(9_000));
    }

    /// Two messages of ONE batch are each stamped by their own first byte: the
    /// source is asked about the second message's offset, and a batch that
    /// crosses a packet boundary between its messages reports two instants.
    /// The answer here is a function of the offset alone, so a stamp taken once
    /// per unit gives both messages the first's and fails.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn each_message_of_a_batch_is_stamped_by_its_own_first_byte() {
        let mut s = PassiveSession::new();
        let keepalive = crate::wire_const::T_MID_KEEP_ALIVE;
        s.push(Direction::A, &framed(&[keepalive, keepalive], 2));
        let at = |offset: usize| Some(offset as u64 * 1_000);
        let first = s.next_frame_with(Direction::A, &at).expect("first");
        let second = s.next_frame_with(Direction::A, &at).expect("second");
        assert_eq!((first.batch_index, second.batch_index), (0, 1));
        assert_eq!(
            (first.observed_at_ns, second.observed_at_ns),
            (Some(2_000), Some(3_000)),
            "past a two-byte prefix, at byte 0 and byte 1 of the unit's body"
        );
        assert_eq!(
            s.half(Direction::A).last_seen_ns,
            Some(3_000),
            "the direction was last heard from at its latest record"
        );
    }

    /// Where the source cannot say, the observer's clock stands in; where
    /// neither can, the frame has no instant. And a direction's last-seen
    /// instant is the LATEST its records carried, so a record captured out of
    /// order does not make the direction look to have gone quiet.
    #[test]
    fn a_source_with_no_answer_falls_back_and_last_seen_keeps_the_latest() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&init_wire(false, Vec::new()), 2));
        let none = s
            .next_frame_with(Direction::A, &|_| None)
            .expect("init syn");
        assert_eq!(
            (none.observed_at_ns, none.observed_at_ms),
            (None, None),
            "no source answer and no clock: no instant"
        );

        s.observe_at_nanos(5_000_000_000);
        s.push(Direction::A, &framed(&open_wire_leased(false, 10_000), 2));
        let fallback = s
            .next_frame_with(Direction::A, &|_| None)
            .expect("open syn");
        assert_eq!(fallback.observed_at_ns, Some(5_000_000_000));

        // A later unit whose packet was captured EARLIER than the last one.
        s.push(Direction::A, &framed(&close_wire(), 2));
        let late = s
            .next_frame_with(Direction::A, &|_| Some(7_000_000_000))
            .expect("close");
        assert_eq!(late.observed_at_ns, Some(7_000_000_000));
        s.push(Direction::A, &framed(&close_wire(), 2));
        let early = s
            .next_frame_with(Direction::A, &|_| Some(6_000_000_000))
            .expect("close again");
        assert_eq!(early.observed_at_ns, Some(6_000_000_000));
        assert_eq!(
            s.half(Direction::A).last_seen_ns,
            Some(7_000_000_000),
            "the latest instant any record carried, not the last record's"
        );
    }

    /// The millisecond reading is the nanosecond one divided down, for every
    /// frame and every entry point -- one stored value, two spellings -- and the
    /// millisecond entry point widens without moving a value.
    #[test]
    fn the_millisecond_clock_is_the_nanosecond_one_rounded_down() {
        for ns in [
            0u64,
            999_999,
            1_000_000,
            1_999_999,
            1_700_000_000_123_456_789,
        ] {
            let mut s = PassiveSession::new();
            s.observe_at_nanos(ns);
            s.push(Direction::A, &framed(&init_wire(false, Vec::new()), 2));
            let f = s.next_frame(Direction::A).expect("init syn");
            assert_eq!(f.observed_at_ns, Some(ns));
            assert_eq!(f.observed_at_ms, Some(ns / 1_000_000), "ns = {ns}");
            assert_eq!(s.observed_at(), Some(ns / 1_000_000));
            assert_eq!(s.observed_at_nanos(), Some(ns));
            let half = s.half(Direction::A);
            assert_eq!(half.last_seen_ns, Some(ns));
            assert_eq!(half.last_seen_ms, Some(ns / 1_000_000));
        }

        let mut by_ms = PassiveSession::new();
        by_ms.observe_at(1_234);
        assert_eq!(by_ms.observed_at(), Some(1_234));
        assert_eq!(
            by_ms.observed_at_nanos(),
            Some(1_234_000_000),
            "the millisecond entry point keeps no digits it was not given"
        );
        assert_eq!(PassiveSession::new().observed_at_nanos(), None);
    }

    fn unit_ext(id: u8) -> ExtEntryOwned {
        ExtEntryOwned {
            header: id,
            body: wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtUnit(
                wz_codecs::ext_unit::ExtUnit::default(),
            ),
        }
    }

    /// The z64 `QoSLink` (`zextz64!(0x1, false)`, header `0x21`) carrying
    /// `value` as its body.
    fn qos_link_ext(value: u64) -> ExtEntryOwned {
        ExtEntryOwned {
            header: est_ext::QOS | crate::ext_header::EXT_ENC_Z64,
            body: wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZint(
                wz_codecs::ext_zint::ExtZint { value },
            ),
        }
    }

    /// THE reframing case, which no wz-to-wz fixture reaches: a session that
    /// negotiates `LowLatency` on both Inits switches its stream prefix from
    /// 2 bytes to 4 AT ESTABLISHED — not at Init.
    ///
    /// The assertion is that the SAME observer reads the handshake at width 2
    /// and the post-Open frame at width 4 without being told. An observer that
    /// flipped at Init would mis-frame the Open; one that never flipped would
    /// mis-frame everything after it.
    ///
    /// ⚠ R2789 (open debt 812) — this test feeds ONE direction past the Open,
    /// so on its own it cannot tell a per-direction flip from a session-wide
    /// one, and it stayed green for months while the session-wide one was
    /// wrong. The sibling below feeds the `OpenAck` and is the one that grades
    /// that; the `Direction::B` line added here is this test's own half.
    #[test]
    fn a_lowlatency_session_reframes_at_established_and_not_before() {
        let ll = || vec![unit_ext(est_ext::LOWLATENCY)];
        let mut s = PassiveSession::new();

        // Handshake: 2-byte prefixes on both sides.
        s.push(Direction::A, &framed(&init_wire(false, ll()), 2));
        s.push(Direction::B, &framed(&init_wire(true, ll()), 2));
        s.push(Direction::A, &framed(&open_wire(false), 2));

        let f = s.next_frame(Direction::A).expect("InitSyn");
        assert!(matches!(f.frame, Ok(InboundFrame::Init { .. })));
        assert_eq!(f.prefix_width, PREFIX_WIDTH_UNIVERSAL);
        assert_eq!(f.context.phase, SessionPhase::HalfInit);

        let f = s.next_frame(Direction::B).expect("InitAck");
        assert_eq!(f.context.phase, SessionPhase::InitComplete);
        assert_eq!(f.context.lowlatency(), Some(true), "both sides offered 0x5");
        assert!(
            !f.context.lowlatency_active(Direction::A),
            "negotiated is not yet IN FORCE — the Open still rides the 2-byte prefix"
        );
        assert_eq!(f.context.prefix_width(Direction::A), PREFIX_WIDTH_UNIVERSAL);

        let f = s.next_frame(Direction::A).expect("OpenSyn");
        assert_eq!(
            f.prefix_width, PREFIX_WIDTH_UNIVERSAL,
            "the Open itself was framed under the OLD width"
        );
        assert_eq!(f.context.phase, SessionPhase::Established);
        assert!(
            f.context.lowlatency_active(Direction::A),
            "in force from here — for A, which just carried its Open"
        );
        // R2789 (open debt 812) — and NOT for B, which has not. The sibling
        // test below feeds B's `OpenAck` and reads past it; this line is the
        // half of that fact this test can hold on its own.
        assert!(
            !f.context.lowlatency_active(Direction::B),
            "B has not carried its own Open, so B is still narrow"
        );

        // From here the wire is 4-byte prefixed. A KeepAlive is the smallest
        // post-establishment frame that decodes.
        let ka = vec![wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        s.push(Direction::A, &framed(&ka, 4));
        let f = s
            .next_frame(Direction::A)
            .expect("post-establishment frame");
        assert_eq!(
            f.prefix_width, PREFIX_WIDTH_LOWLATENCY,
            "the observer followed the reframing with no caller involvement"
        );
        assert!(f.frame.is_ok(), "and the body still decodes: {:?}", f.frame);
    }

    /// The sibling above feeds ONE direction past the Open, so it cannot see
    /// the half this one is about: the reframing is PER DIRECTION, and the
    /// peer's `OpenAck` is still narrow when the first `Open` has already
    /// gone by.
    ///
    /// A consumer reported it from the wire: a negotiated lean capture carries
    /// 15 TCP payloads — 4 handshake at a 2-byte prefix, then 11 lean at 4 —
    /// and the field document stopped at 3. Each side switches what it SENDS
    /// after it has sent its own `Open`, so an observer that takes the width
    /// from one session-wide phase reads the other direction's `OpenAck`,
    /// which is still 2-byte framed, as if it were 4.
    #[test]
    fn a_lean_link_reframes_per_direction_so_the_openack_is_still_narrow() {
        let ll = || vec![unit_ext(est_ext::LOWLATENCY)];
        let mut s = PassiveSession::new();

        // The whole handshake is 2-byte framed on BOTH sides — including the
        // `OpenAck`, which is the frame the sibling test never feeds.
        s.push(Direction::A, &framed(&init_wire(false, ll()), 2));
        s.push(Direction::B, &framed(&init_wire(true, ll()), 2));
        s.push(Direction::A, &framed(&open_wire(false), 2));
        s.push(Direction::B, &framed(&open_wire(true), 2));

        let _ = s.next_frame(Direction::A).expect("InitSyn");
        let _ = s.next_frame(Direction::B).expect("InitAck");

        let f = s.next_frame(Direction::A).expect("OpenSyn");
        assert_eq!(
            f.prefix_width, PREFIX_WIDTH_UNIVERSAL,
            "the Open itself rides the old width"
        );

        // THE CASE. A has carried its own Open; B has not. B's bytes are still
        // narrow, and an observer that flipped the whole session at A's Open
        // reads this length field four bytes wide.
        let f = s
            .next_frame(Direction::B)
            .expect("OpenAck — still 2-byte framed because B has not opened yet");
        assert_eq!(
            f.prefix_width, PREFIX_WIDTH_UNIVERSAL,
            "B had not carried its own Open, so B is still narrow"
        );
        assert!(
            matches!(f.frame, Ok(InboundFrame::Open { .. })),
            "and it decodes as the Open it is: {:?}",
            f.frame
        );

        // From here BOTH directions are lean, each on its own account.
        let ka = vec![wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        s.push(Direction::A, &framed(&ka, 4));
        s.push(Direction::B, &framed(&ka, 4));

        let fa = s.next_frame(Direction::A).expect("A lean");
        assert_eq!(fa.prefix_width, PREFIX_WIDTH_LOWLATENCY);
        assert!(fa.frame.is_ok(), "A body decodes: {:?}", fa.frame);

        let fb = s.next_frame(Direction::B).expect("B lean");
        assert_eq!(
            fb.prefix_width, PREFIX_WIDTH_LOWLATENCY,
            "B went lean at its OWN Open, not at A's"
        );
        assert!(fb.frame.is_ok(), "B body decodes: {:?}", fb.frame);
    }

    /// R2800 — the SAME shape as a consumer's failing capture, end to end:
    /// 15 frames on the wire, 4 handshake and 11 lean, both directions.
    ///
    /// The sibling witness above proves the width moves per direction, but it
    /// feeds exactly ONE lean frame each way, so it cannot distinguish "the
    /// first lean frame reads" from "the lean RUN reads". A consumer reported
    /// a 15-frame lean capture yielding only 3 messages at their layer, which
    /// is the shape a desync one frame into the run would produce and which
    /// the sibling test would pass through unnoticed.
    ///
    /// The COUNT is the whole point. If this reader stops early the number
    /// here drops and the defect is in this module; if it reads all 15 then a
    /// same-shaped capture is read whole here and the loss is on the far side
    /// of whatever boundary the consumer calls through. That is the cheap
    /// split, and it is cheap only on this side.
    #[test]
    fn a_lean_run_is_read_whole_and_not_just_its_first_frame() {
        let ll = || vec![unit_ext(est_ext::LOWLATENCY)];
        let mut s = PassiveSession::new();

        // 4 handshake frames, 2-byte framed on both sides.
        s.push(Direction::A, &framed(&init_wire(false, ll()), 2));
        s.push(Direction::B, &framed(&init_wire(true, ll()), 2));
        s.push(Direction::A, &framed(&open_wire(false), 2));
        s.push(Direction::B, &framed(&open_wire(true), 2));

        // 11 lean frames, 4-byte framed, split across the two directions.
        let ka = vec![wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        for i in 0..11 {
            let d = if i % 2 == 0 {
                Direction::A
            } else {
                Direction::B
            };
            s.push(d, &framed(&ka, 4));
        }

        // Drain both directions until neither yields anything more.
        let mut read = 0usize;
        let mut decoded = 0usize;
        loop {
            let mut progressed = false;
            for d in [Direction::A, Direction::B] {
                // `next_frame` answers `Err(PassiveStall)` when the direction
                // has no complete frame left; every byte is already pushed, so
                // a stall here means "that direction is drained".
                while let Ok(f) = s.next_frame(d) {
                    read += 1;
                    if f.frame.is_ok() {
                        decoded += 1;
                    }
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }

        assert_eq!(read, 15, "every frame on the wire is framed off");
        assert_eq!(
            decoded, 15,
            "and every one of them decodes -- a lean RUN, not just its first frame"
        );
    }

    /// R2803 — the same run again, but fed and drained THE WAY THE CAPTURE
    /// PATH DOES IT: one packet pushed at a time, both directions drained
    /// after each push.
    ///
    /// The sibling above pushes every byte first and drains once, which is a
    /// shape no capture produces. `wz_capture::…::feed_stream` pushes ONE
    /// direction's packet and then drains A and B in a loop, so the state a
    /// width decision reads is the state that packet ordering produced. A
    /// capture measured through the pcap door reads 4 messages out of 15 while
    /// the sibling reads 15, so the difference is somewhere between these two
    /// drive orders -- and this test is the half of that gap which lives in
    /// THIS module. If it passes, the fault is in the driver, not here.
    ///
    /// The ORDER is the measured one: the opener is the HIGH port, which this
    /// module labels `B`, so `B` carries the non-ack Init and the Open, and
    /// `A` answers with the ack and the OpenAck.
    #[test]
    fn a_lean_run_survives_the_capture_paths_drive_order() {
        let ll = || vec![unit_ext(est_ext::LOWLATENCY)];
        let mut s = PassiveSession::new();
        let mut read = 0usize;

        // Mirrors `feed_stream`: push one packet, then drain both directions
        // until neither yields, breaking on either stall exactly as it does.
        let drain = |s: &mut PassiveSession, read: &mut usize| loop {
            let mut progressed = false;
            for dir in [Direction::A, Direction::B] {
                loop {
                    match s.next_frame(dir) {
                        Ok(_) => {
                            *read += 1;
                            progressed = true;
                        }
                        Err(PassiveStall::NeedMoreBytes) => break,
                        Err(PassiveStall::Desynchronised { .. }) => break,
                    }
                }
            }
            if !progressed {
                return;
            }
        };

        s.push(Direction::B, &framed(&init_wire(false, ll()), 2));
        drain(&mut s, &mut read);
        s.push(Direction::A, &framed(&init_wire(true, ll()), 2));
        drain(&mut s, &mut read);
        s.push(Direction::B, &framed(&open_wire(false), 2));
        drain(&mut s, &mut read);
        s.push(Direction::A, &framed(&open_wire(true), 2));
        drain(&mut s, &mut read);
        assert_eq!(read, 4, "the handshake reads, which is the part that works");

        // The lean run, one packet at a time, the way the capture carried it.
        let ka = vec![wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        for i in 0..11 {
            let d = if i % 2 == 0 {
                Direction::B
            } else {
                Direction::A
            };
            s.push(d, &framed(&ka, 4));
            drain(&mut s, &mut read);
        }

        assert_eq!(
            read, 15,
            "the lean run reads under the driver's order too -- a shortfall here \
             is this module's, and a shortfall only through the pcap door is the \
             driver's"
        );
    }

    /// A negotiated lean link carries a real network body with no Frame/SN.
    /// Keep the following KeepAlive readable as well as decoding the data.
    #[test]
    #[cfg(feature = "codec-declare")]
    fn a_lean_links_network_message_decodes_without_a_frame() {
        let ll = || vec![unit_ext(est_ext::LOWLATENCY)];
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&init_wire(false, ll()), 2));
        s.push(Direction::B, &framed(&init_wire(true, ll()), 2));
        s.push(Direction::A, &framed(&open_wire(false), 2));
        s.push(Direction::B, &framed(&open_wire(true), 2));
        for dir in [Direction::A, Direction::B, Direction::A, Direction::B] {
            s.next_frame(dir).expect("the handshake reads");
        }
        assert_eq!(
            s.context().prefix_width(Direction::A),
            PREFIX_WIDTH_LOWLATENCY,
            "A carried its Open, so A is lean -- the framing is not the gap"
        );

        // A bare network message, 4-byte framed, exactly as a lean link sends
        // it. `0x9e` is a network header, not a transport MID. The suffix
        // length is six; the former framing-only fixture declared eighteen
        // and proved only framing, not body decoding.
        let network: Vec<u8> = vec![
            0x9e, 0x21, 0x08, 0x62, 0x01, 0x00, 0x06, b'd', b'e', b'm', b'o', b'/', b'x',
        ];
        s.push(Direction::A, &framed(&network, 4));

        let got = s.next_frame(Direction::A).expect("the lean body is framed");
        assert!(matches!(got.frame, Ok(InboundFrame::Network { .. })));
        assert_eq!(got.batch_offset, Some(0));
        assert_eq!(got.sn_verdict, None);
        assert_eq!(got.reserved_header_bits, 0);
        let Carried::Batch(batch) = got.carried else {
            panic!("network body absent")
        };
        assert!(batch.is_complete(), "{batch:?}");
        assert_eq!(batch.spans, [(0, network.len())]);
        assert!(matches!(
            batch.messages.as_slice(),
            [crate::network_message::NetworkMessage::Declare(_)]
        ));

        // THE PART THAT MATTERS: the stream is still alive. A desync abandons
        // everything behind it, which is how one unreadable Declare cost a real
        // capture 20 KiB. A KeepAlive after it must still read.
        let ka = vec![wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        s.push(Direction::A, &framed(&ka, 4));
        let after = s
            .next_frame(Direction::A)
            .expect("the frame AFTER an undecodable one still reads");
        assert!(after.frame.is_ok(), "and it decodes: {:?}", after.frame);
    }

    #[test]
    fn discarding_a_lean_network_body_counts_its_own_kind() {
        let mut s = established(vec![unit_ext(est_ext::LOWLATENCY)]);
        s.push(Direction::A, &framed(&oam_record(7), 4));
        let mut list = crate::passive_messages::MessageList::new();
        list.push(s.next_frame(Direction::A).expect("network body"));
        let mut census = crate::passive_messages::DroppedFrameCensus::default();
        let source = crate::passive_messages::NoBytes;
        let went = list.discard_oldest(&source, 1, &mut census, |_, _, _| {});
        assert_eq!(went, 1, "one body held");
        assert_eq!(census.total(), 1);
        assert_eq!(census.network(), 1);
        assert_eq!(census.frame(), 0);
        assert_eq!(census.unknown(), 0);
    }

    #[test]
    fn universal_links_still_require_a_frame_for_network_data() {
        let record = oam_record(7);
        let mut bare = established(vec![]);
        bare.push(Direction::A, &framed(&record, 2));
        assert!(bare.next_frame(Direction::A).is_err());
        let mut wrapped = established(vec![]);
        wrapped.push(Direction::A, &framed(&frame_wire(0, &record), 2));
        let got = wrapped.next_frame(Direction::A).expect("universal Frame");
        assert!(matches!(got.frame, Ok(InboundFrame::Frame { .. })));
        let Carried::Batch(batch) = got.carried else {
            panic!("missing batch")
        };
        assert!(batch.is_complete());
        assert_eq!(batch.messages.len(), 1);
    }

    /// One unit holding two Frames: the sender put a message of the other
    /// reliability into the open batch behind a second Frame header. Each Frame
    /// is a message of its own, with its own records and its own sn, and the
    /// unit reads whole; the second Frame is not absorbed into the first one's
    /// payload as an unknown record.
    #[test]
    fn a_second_frame_in_one_unit_is_a_message_with_its_own_records() {
        let mut s = established(vec![]);
        let reliable_records = [oam_record(7), oam_record(8)].concat();
        let reliable = frame_wire(4, &reliable_records);
        let mut best_effort = vec![wz_codecs::wire_const::T_MID_FRAME];
        crate::vle::encode_vle_u64_into(&mut best_effort, 9);
        best_effort.extend_from_slice(&oam_record(9));
        let unit = [reliable.clone(), best_effort].concat();
        s.push(Direction::A, &framed(&unit, 2));

        let first = s.next_frame(Direction::A).expect("the first Frame");
        match &first.frame {
            Ok(InboundFrame::Frame {
                reliable: true,
                sn: 4,
                payload,
                ..
            }) => assert_eq!(payload.as_slice(), reliable_records.as_slice()),
            other => panic!("expected the reliable Frame, got {other:?}"),
        }
        let Carried::Batch(batch) = &first.carried else {
            panic!("missing batch")
        };
        let ids = |batch: &BatchParse| -> Vec<u64> {
            batch
                .messages
                .iter()
                .filter_map(|m| match m {
                    crate::network_message::NetworkMessage::Oam(o) => Some(o.id),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(ids(batch), vec![7, 8]);
        assert!(batch.is_complete());
        assert_eq!(batch.next_message_at, Some(reliable_records.len()));
        assert_eq!(first.unit_offset, 0);
        assert_eq!(
            first.batch_offset,
            Some(2),
            "the payload begins behind its header"
        );
        assert!(first.unit_read_whole);

        let second = s.next_frame(Direction::A).expect("the second Frame");
        match &second.frame {
            Ok(InboundFrame::Frame {
                reliable: false,
                sn: 9,
                ..
            }) => {}
            other => panic!("expected the best-effort Frame, got {other:?}"),
        }
        let Carried::Batch(batch) = &second.carried else {
            panic!("missing batch")
        };
        assert_eq!(ids(batch), vec![9]);
        assert!(batch.is_complete());
        assert_eq!(batch.next_message_at, None);
        assert_eq!(second.unit_offset, reliable.len());
        assert_eq!(second.batch_offset, Some(2));
        assert!(second.unit_read_whole);
    }

    /// The datagram `frame_wire(4, records)` read on an established session,
    /// with how its unit read.
    fn one_frame_unit(records: &[u8]) -> (Vec<PassiveFrame>, Option<UnitReading>) {
        let mut s = established(vec![]);
        let unit = s.next_datagram(Direction::A, &frame_wire(4, records), 0);
        let reading = UnitReading::of_frames(&unit);
        (unit, reading)
    }

    /// A RECORD OF NEITHER SPACE FAILS THE BATCH. A reliable `Frame` whose
    /// first record is an OAM and whose next record's id is `0x18`, in neither
    /// the transport nor the network space: upstream's `Frame` reader rewinds
    /// to it, its batch loop cannot read it as a transport message either, and
    /// the batch is dropped. The unit is residual, the OAM before it is still
    /// read, and the walk says where it stopped.
    #[test]
    fn a_frame_record_of_neither_space_leaves_its_unit_residual() {
        let records = [oam_record(7), vec![0x18, 0xAB, 0xCD]].concat();
        let (unit, reading) = one_frame_unit(&records);
        assert_eq!(unit.len(), 1, "{unit:?}");
        let Carried::Batch(batch) = &unit[0].carried else {
            panic!("missing batch: {unit:?}")
        };
        assert!(matches!(
            batch.halt,
            Some(crate::network_message::BatchHalt::UnknownMid { mid: 0x18, .. })
        ));
        assert!(batch.fails_the_frames_batch());
        assert!(!unit[0].unit_read_whole, "{unit:?}");
        assert_eq!(reading, Some(UnitReading::Residual));
        assert!(!unit_reads_whole(&frame_wire(4, &records)));
    }

    /// A RECORD THAT DOES NOT DECODE FAILS THE BATCH. The second record keeps
    /// only its header byte, so it cannot be decoded: upstream rewinds to it,
    /// an OAM header is no transport message, and the batch is dropped.
    #[test]
    fn a_frame_record_that_does_not_decode_leaves_its_unit_residual() {
        let records = [oam_record(7), vec![oam_record(8)[0]]].concat();
        let (unit, reading) = one_frame_unit(&records);
        let Carried::Batch(batch) = &unit[0].carried else {
            panic!("missing batch: {unit:?}")
        };
        assert!(matches!(
            batch.halt,
            Some(crate::network_message::BatchHalt::CodecError { .. })
        ));
        assert!(!unit[0].unit_read_whole, "{unit:?}");
        assert_eq!(reading, Some(UnitReading::Residual));
        assert!(!unit_reads_whole(&frame_wire(4, &records)));
    }

    /// A TRANSPORT MESSAGE THAT DECODES behind a `Frame`'s records is the next
    /// message of the batch, as upstream's loop reads it after the rewind: a
    /// `Frame` of one OAM and a `KeepAlive` in one datagram read whole, in the
    /// walk and in the probe alike.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn a_keep_alive_behind_a_frames_records_is_read_and_the_unit_is_whole() {
        let mut wire = frame_wire(4, &oam_record(7));
        wire.push(wz_codecs::wire_const::T_MID_KEEP_ALIVE);
        let mut s = established(vec![]);
        let unit = s.next_datagram(Direction::A, &wire, 0);
        assert_eq!(unit.len(), 2, "{unit:?}");
        assert!(unit[1].frame.is_ok(), "{unit:?}");
        assert_eq!(
            unit[1].unit_offset,
            wire.len() - 1,
            "the KeepAlive's own byte"
        );
        assert!(unit.iter().all(|f| f.unit_read_whole), "{unit:?}");
        assert_eq!(UnitReading::of_frames(&unit), Some(UnitReading::Explained));
        assert!(unit_reads_whole(&wire));
    }

    #[test]
    fn lean_network_is_single_and_truncation_does_not_kill_the_stream() {
        let mut s = established(vec![unit_ext(est_ext::LOWLATENCY)]);
        let valid = oam_record(7);
        let mut extra = valid.clone();
        extra.extend_from_slice(&oam_record(8));
        for body in [&valid[..1], extra.as_slice(), valid.as_slice()] {
            s.push(Direction::A, &framed(body, 4));
        }
        let truncated = s
            .next_frame(Direction::A)
            .expect("truncated body stays framed");
        let Carried::Batch(batch) = truncated.carried else {
            panic!("missing parse")
        };
        assert!(!batch.is_complete());
        assert_eq!(batch.unparsed_bytes, 1);
        let extra = s
            .next_frame(Direction::A)
            .expect("extra record stays framed");
        let Carried::Batch(batch) = extra.carried else {
            panic!("missing parse")
        };
        assert_eq!(batch.messages.len(), 1);
        assert!(!batch.is_complete());
        assert_eq!(batch.unparsed_bytes, valid.len());
        let after = s.next_frame(Direction::A).expect("the next unit reads");
        let Carried::Batch(batch) = after.carried else {
            panic!("missing parse")
        };
        assert!(batch.is_complete());
        assert_eq!(batch.messages.len(), 1);
        assert_eq!(s.reserved_headers(Direction::A), 0);
    }

    /// The negative arm: without the `0x5` offer on BOTH sides the width never
    /// moves. One-sided offers are the interesting half — `&=` must reject
    /// them.
    #[test]
    fn one_sided_lowlatency_never_reframes() {
        for (a, b) in [
            (vec![unit_ext(est_ext::LOWLATENCY)], vec![]),
            (vec![], vec![unit_ext(est_ext::LOWLATENCY)]),
            (vec![], vec![]),
        ] {
            let mut s = PassiveSession::new();
            s.push(Direction::A, &framed(&init_wire(false, a), 2));
            s.push(Direction::B, &framed(&init_wire(true, b), 2));
            s.push(Direction::A, &framed(&open_wire(false), 2));
            for dir in [Direction::A, Direction::B, Direction::A] {
                let _ = s.next_frame(dir);
            }
            let ctx = s.context();
            assert_eq!(ctx.phase, SessionPhase::Established);
            assert_eq!(
                ctx.lowlatency(),
                Some(false),
                "an AND over a missing offer is false"
            );
            assert_eq!(ctx.prefix_width(Direction::A), PREFIX_WIDTH_UNIVERSAL);
        }
    }

    /// A reader that attaches AFTER the handshake sees an Open with no Inits.
    /// It must not claim a negotiation — the `Open` -> Established transition
    /// is guarded on having actually observed both Inits, so a mid-session
    /// attach stays honest about what it does not know.
    #[test]
    fn a_mid_session_attach_does_not_invent_a_negotiation() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&open_wire(false), 2));
        let f = s.next_frame(Direction::A).expect("the Open decodes");
        assert!(
            matches!(f.frame, Ok(InboundFrame::Open { .. })),
            "got {:?}",
            f.frame
        );
        let ctx = s.context();
        assert_eq!(
            ctx.phase,
            SessionPhase::Unseen,
            "an Open without Inits does not establish anything the observer knows"
        );
        assert!(!ctx.negotiated());
        assert_eq!(ctx.patch, None);
        assert!(!ctx.fragmentation_markers());
    }

    /// A retransmitted Init in the SAME direction must not be folded twice.
    /// `&=` is idempotent, but the phase transition is not: a second fold of
    /// direction A would read as "both sides seen" and declare a negotiation
    /// off one peer.
    #[test]
    fn a_repeated_init_on_one_direction_does_not_complete_the_fold() {
        let mut s = PassiveSession::new();
        let wire = framed(&init_wire(false, vec![]), 2);
        s.push(Direction::A, &wire);
        s.push(Direction::A, &wire);
        let _ = s.next_frame(Direction::A);
        let _ = s.next_frame(Direction::A);
        assert_eq!(s.context().phase, SessionPhase::HalfInit);
        assert!(!s.context().negotiated());
    }

    /// Nothing is known of a context's handshake cells: no negotiation, three
    /// unknown capabilities, no patch level, no size parameters, no version.
    fn assert_nothing_negotiated(ctx: &FlowContext) {
        assert!(!ctx.negotiated(), "{ctx:?}");
        assert_eq!(
            (ctx.lowlatency(), ctx.compression(), ctx.qos()),
            (None, None, None),
            "an unknown capability is unknown, not the starting value of the fold: {ctx:?}"
        );
        assert_eq!(ctx.patch, None, "{ctx:?}");
        assert_eq!(ctx.sn_mask(), None, "{ctx:?}");
        assert_eq!(ctx.batch_size(), None, "{ctx:?}");
        assert_eq!(ctx.version, None, "{ctx:?}");
    }

    /// A FLOW THAT BEGINS AT ITS CLOSE NEGOTIATED NOTHING, from either end.
    ///
    /// The `Close` moves the phase to `Closed` from `Unseen`, and the phase is
    /// where the session IS: before the fix `negotiated()` was read off it, so
    /// this flow answered `true` and every capability read as the `true` the
    /// fold starts from.
    #[test]
    fn a_flow_that_begins_at_its_close_negotiated_nothing() {
        for direction in [Direction::A, Direction::B] {
            let mut s = PassiveSession::new();
            s.push(direction, &framed(&close_wire(), 2));
            let f = s.next_frame(direction).expect("the Close decodes");
            assert!(
                matches!(f.frame, Ok(InboundFrame::Close { .. })),
                "{:?}",
                f.frame
            );
            let ctx = s.context();
            assert_eq!(ctx.phase, SessionPhase::Closed);
            assert_nothing_negotiated(&ctx);
            assert_eq!(f.context, ctx, "the frame carries the context as of itself");
            assert!(s.half(direction).close_seen);
        }
    }

    /// A SESSION JOINED AFTER ITS HANDSHAKE stays un-negotiated through to its
    /// `Close`, and its messages are read exactly as they were.
    ///
    /// The second half is the one a fix to the reported value could break: the
    /// Frame is a batch under the universal framing, and a Fragment is routed to
    /// the chain router with no ring (no InitAck gave it a size), where it begins
    /// a chain.
    #[test]
    fn a_session_joined_after_its_handshake_stays_unnegotiated_to_its_close() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&open_wire(false), 2));
        s.push(Direction::A, &framed(&frame_wire(0, &oam_record(7)), 2));
        #[cfg(feature = "reassembly")]
        s.push(Direction::B, &framed(&fragment_wire(3, true, &[0xAB]), 2));
        s.push(Direction::B, &framed(&close_wire(), 2));

        let open = s.next_frame(Direction::A).expect("the Open decodes");
        assert!(matches!(open.frame, Ok(InboundFrame::Open { .. })));
        assert_nothing_negotiated(&s.context());
        assert_eq!(s.context().phase, SessionPhase::Unseen);

        let frame = s.next_frame(Direction::A).expect("the Frame decodes");
        match frame.carried {
            Carried::Batch(b) => assert_eq!(b.messages.len(), 1, "read as a plain batch"),
            other => panic!("expected a decoded batch, got {other:?}"),
        }
        #[cfg(feature = "reassembly")]
        {
            let fragment = s.next_frame(Direction::B).expect("the Fragment decodes");
            assert!(
                matches!(
                    fragment.carried,
                    Carried::Fragment {
                        outcome: IngestOutcome::Begun,
                        displaced: None,
                    }
                ),
                "{:?}",
                fragment.carried
            );
        }
        let close = s.next_frame(Direction::B).expect("the Close decodes");
        assert!(matches!(close.frame, Ok(InboundFrame::Close { .. })));
        assert_eq!(s.context().phase, SessionPhase::Closed);
        assert_nothing_negotiated(&s.context());
    }

    /// ONE INIT SETTLES NOTHING, and neither does a `Close` after it.
    ///
    /// The InitSyn is an offer; the session's value is the `&=` of both offers,
    /// so a context holding one Init has a phase and the facts that Init
    /// announced (`version`, `patch`) and no capability.
    #[test]
    fn one_init_negotiates_nothing_and_a_close_after_it_settles_nothing() {
        let offered = || vec![unit_ext(est_ext::QOS), unit_ext(est_ext::COMPRESSION)];
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&init_wire(false, offered()), 2));
        s.next_frame(Direction::A).expect("the InitSyn decodes");
        let ctx = s.context();
        assert_eq!(ctx.phase, SessionPhase::HalfInit);
        assert!(!ctx.negotiated());
        assert_eq!(
            (ctx.lowlatency(), ctx.compression(), ctx.qos()),
            (None, None, None)
        );
        assert_eq!(
            ctx.version,
            Some(0x09),
            "what the one Init announced is kept"
        );
        assert_eq!(ctx.patch, Some(0));

        s.push(Direction::B, &framed(&close_wire(), 2));
        s.next_frame(Direction::B).expect("the Close decodes");
        let ctx = s.context();
        assert_eq!(ctx.phase, SessionPhase::Closed);
        assert!(!ctx.negotiated(), "a Close does not complete a handshake");
        assert_eq!(
            (ctx.lowlatency(), ctx.compression(), ctx.qos()),
            (None, None, None)
        );
        assert_eq!(ctx.version, Some(0x09));
    }

    /// THE INIT PAIR IS THE NEGOTIATION. With no `Open` ever seen the context is
    /// `InitComplete` and every capability is the `&=` of the two offers, and a
    /// `Close` afterwards retracts none of it.
    ///
    /// The offers differ per capability and per side, so that a value taken from
    /// either Init alone is wrong for at least one of the three: A offers QoS
    /// and compression, B offers QoS and lowlatency.
    #[test]
    fn an_init_pair_without_an_open_is_negotiated_and_a_close_keeps_it() {
        let mut s = PassiveSession::new();
        s.push(
            Direction::A,
            &framed(
                &init_wire(
                    false,
                    vec![unit_ext(est_ext::QOS), unit_ext(est_ext::COMPRESSION)],
                ),
                2,
            ),
        );
        s.push(
            Direction::B,
            &framed(
                &init_wire(
                    true,
                    vec![unit_ext(est_ext::QOS), unit_ext(est_ext::LOWLATENCY)],
                ),
                2,
            ),
        );
        s.next_frame(Direction::A).expect("the InitSyn decodes");
        s.next_frame(Direction::B).expect("the InitAck decodes");
        let settled = |ctx: &FlowContext| {
            assert!(ctx.negotiated(), "{ctx:?}");
            assert_eq!(
                (ctx.lowlatency(), ctx.compression(), ctx.qos()),
                (Some(false), Some(false), Some(true)),
                "{ctx:?}"
            );
            assert!(ctx.sn_mask().is_some(), "the InitAck gave the ring a size");
        };
        let ctx = s.context();
        assert_eq!(ctx.phase, SessionPhase::InitComplete);
        settled(&ctx);

        s.push(Direction::A, &framed(&close_wire(), 2));
        s.next_frame(Direction::A).expect("the Close decodes");
        let ctx = s.context();
        assert_eq!(ctx.phase, SessionPhase::Closed);
        settled(&ctx);
    }

    /// EACH CAPABILITY IS THE `&=` OF BOTH OFFERS, for each of the three, in
    /// all four combinations of who offered.
    #[test]
    fn each_capability_is_agreed_only_when_both_sides_offered_it() {
        type Reading = fn(&FlowContext) -> Option<bool>;
        let capabilities: [(u8, Reading); 3] = [
            (est_ext::LOWLATENCY, FlowContext::lowlatency as Reading),
            (est_ext::COMPRESSION, FlowContext::compression as Reading),
            (est_ext::QOS, FlowContext::qos as Reading),
        ];
        for (id, read) in capabilities {
            for (a_offers, b_offers) in [(false, false), (true, false), (false, true), (true, true)]
            {
                let offer = |on: bool| if on { vec![unit_ext(id)] } else { vec![] };
                let mut s = PassiveSession::new();
                s.push(Direction::A, &framed(&init_wire(false, offer(a_offers)), 2));
                s.push(Direction::B, &framed(&init_wire(true, offer(b_offers)), 2));
                s.next_frame(Direction::A).expect("the InitSyn decodes");
                s.next_frame(Direction::B).expect("the InitAck decodes");
                assert_eq!(
                    read(&s.context()),
                    Some(a_offers && b_offers),
                    "capability {id:#x} offered by A: {a_offers}, by B: {b_offers}"
                );
            }
        }
    }

    /// A QoS offer as an Init chain can carry it: absent, in upstream's unit
    /// form, or in its z64 `QoSLink` form with each kind of body, plus the two
    /// shapes upstream refuses. Each variant names the chain it builds.
    #[derive(Clone, Copy, Debug)]
    enum QosOffer {
        Nothing,
        Unit,
        /// `QoSLink`, a band (RealTime..=DataHigh), what upstream writes for an
        /// endpoint with `prio=`: `0b010 | (1 << 3) | (4 << 11)`.
        LinkBand,
        /// `QoSLink`, a class alone (reliable), an endpoint with `rel=`:
        /// `0b100 | (1 << 19)`.
        LinkClass,
        /// `QoSLink`, body `1`: QoS with neither, which upstream's reader
        /// accepts and its writer never produces.
        LinkBare,
        /// `QoSLink`, body `0`: upstream's `NoQoS`.
        LinkZero,
        /// `QoSLink`, a tag upstream has no state for.
        LinkReserved,
        /// `QoSLink`, a band whose start priority is 9.
        LinkBadPriority,
        /// Both forms on one chain.
        BothForms,
    }

    impl QosOffer {
        const ALL: [QosOffer; 9] = [
            QosOffer::Nothing,
            QosOffer::Unit,
            QosOffer::LinkBand,
            QosOffer::LinkClass,
            QosOffer::LinkBare,
            QosOffer::LinkZero,
            QosOffer::LinkReserved,
            QosOffer::LinkBadPriority,
            QosOffer::BothForms,
        ];

        fn chain(self) -> Vec<ExtEntryOwned> {
            match self {
                QosOffer::Nothing => vec![],
                QosOffer::Unit => vec![unit_ext(est_ext::QOS)],
                QosOffer::LinkBand => vec![qos_link_ext(0b010 | (1 << 3) | (4 << 11))],
                QosOffer::LinkClass => vec![qos_link_ext(0b100 | (1 << 19))],
                QosOffer::LinkBare => vec![qos_link_ext(1)],
                QosOffer::LinkZero => vec![qos_link_ext(0)],
                QosOffer::LinkReserved => vec![qos_link_ext(0b1000)],
                QosOffer::LinkBadPriority => vec![qos_link_ext(0b010 | (9 << 3))],
                QosOffer::BothForms => vec![
                    unit_ext(est_ext::QOS),
                    qos_link_ext(0b010 | (1 << 3) | (4 << 11)),
                ],
            }
        }

        /// Whether upstream's reader takes this chain for QoS, written from its
        /// `try_from_exts` / `try_from_u64` and not from the code under test: a
        /// unit entry, and a `QoSLink` whose body is `1` or carries a band or a
        /// class, are QoS; no entry and a body of `0` are `NoQoS`; the rest
        /// make the handshake fail and offer nothing.
        fn upstream_reads_as_qos(self) -> bool {
            matches!(
                self,
                QosOffer::Unit | QosOffer::LinkBand | QosOffer::LinkClass | QosOffer::LinkBare
            )
        }
    }

    /// A SESSION'S `qos` IS THE `&=` OF WHAT BOTH INITS OFFER, in either form
    /// and in every combination of forms.
    ///
    /// The unit form was the only one counted: a session whose Inits both
    /// carried the z64 `QoSLink` read `qos: false` beside `negotiated: true`,
    /// although upstream sets `is_qos` for it. Every ordered pair of the nine
    /// chains is folded, so a fold that counts one form only, one DIRECTION
    /// only, or reads a `QoSLink` by its header and not its body, is wrong for
    /// at least one pair. The oracle is upstream's table, written on
    /// [`QosOffer::upstream_reads_as_qos`].
    #[test]
    fn qos_is_agreed_when_both_inits_offer_it_whatever_the_form() {
        let mut agreed = 0usize;
        for a in QosOffer::ALL {
            for b in QosOffer::ALL {
                let mut s = PassiveSession::new();
                s.push(Direction::A, &framed(&init_wire(false, a.chain()), 2));
                s.push(Direction::B, &framed(&init_wire(true, b.chain()), 2));
                s.next_frame(Direction::A).expect("the InitSyn decodes");
                s.next_frame(Direction::B).expect("the InitAck decodes");
                let expected = a.upstream_reads_as_qos() && b.upstream_reads_as_qos();
                assert_eq!(
                    s.context().qos(),
                    Some(expected),
                    "InitSyn offers {a:?}, InitAck offers {b:?}"
                );
                agreed += usize::from(expected);
            }
        }
        assert_eq!(
            agreed,
            4 * 4,
            "four offers upstream reads as QoS on each side, so the table is not vacuous"
        );
    }

    /// A `QoSLink` OFFER SETTLES NOTHING UNTIL THE OTHER INIT IS SEEN, as the
    /// unit form does: the capability stays unknown, not `false`.
    #[test]
    fn a_qoslink_offer_alone_negotiates_nothing() {
        for direction in [Direction::A, Direction::B] {
            let mut s = PassiveSession::new();
            s.push(
                direction,
                &framed(
                    &init_wire(direction == Direction::B, QosOffer::LinkBand.chain()),
                    2,
                ),
            );
            s.next_frame(direction).expect("the Init decodes");
            assert!(!s.context().negotiated());
            assert_eq!(s.context().qos(), None, "{direction:?}");
        }
    }

    /// THE NEGOTIATION IS THE INIT PAIR WHATEVER ELSE HAPPENED, and no read of
    /// the stream moved with it.
    ///
    /// Every sequence of up to five of the six handshake events (an Init and an
    /// Open from the initiator, the same two from the acceptor, a Close from
    /// each) is folded, and after every event:
    ///
    /// * `negotiated()` holds exactly when both Inits were folded;
    /// * an Established session is negotiated, which is why the decoder's
    ///   `negotiated() &&` guards never decided anything their `phase` guards
    ///   did not;
    /// * the two predicates the stream reader asks (`lowlatency_active`,
    ///   `batch_header_active`) equal what the PHASE-based `negotiated` they
    ///   were written against gives for the same state. This is the "reads as
    ///   before" half: the reported value moved, the decisions did not.
    #[test]
    fn the_negotiation_is_the_init_pair_and_no_stream_read_moved_with_it() {
        let offered = || {
            vec![
                unit_ext(est_ext::LOWLATENCY),
                unit_ext(est_ext::COMPRESSION),
                unit_ext(est_ext::QOS),
            ]
        };
        let events: [(Direction, InboundFrame); 6] = [
            (
                Direction::A,
                parse_inbound(&init_wire(false, offered())).expect("InitSyn"),
            ),
            (
                Direction::B,
                parse_inbound(&init_wire(true, offered())).expect("InitAck"),
            ),
            (
                Direction::A,
                parse_inbound(&open_wire(false)).expect("OpenSyn"),
            ),
            (
                Direction::B,
                parse_inbound(&open_wire(true)).expect("OpenAck"),
            ),
            (Direction::A, parse_inbound(&close_wire()).expect("Close")),
            (Direction::B, parse_inbound(&close_wire()).expect("Close")),
        ];
        // The phase-based answer these predicates were written against.
        let phase_negotiated = |phase: SessionPhase| {
            matches!(
                phase,
                SessionPhase::InitComplete | SessionPhase::Established | SessionPhase::Closed
            )
        };
        let mut checked = 0usize;
        let mut closed_without_the_pair = 0usize;
        // Mixed-radix counter over `events.len()` symbols, lengths 1..=5.
        for length in 1..=5u32 {
            for code in 0..(events.len() as u32).pow(length) {
                let mut s = PassiveSession::new();
                let mut inits = [false; 2];
                let mut rest = code;
                for _ in 0..length {
                    let (direction, frame) = &events[(rest % events.len() as u32) as usize];
                    rest /= events.len() as u32;
                    if matches!(frame, InboundFrame::Init { .. }) {
                        inits[usize::from(*direction == Direction::B)] = true;
                    }
                    s.fold(*direction, frame);
                    let ctx = s.context();
                    assert_eq!(ctx.negotiated(), inits[0] && inits[1], "{ctx:?}");
                    if ctx.phase == SessionPhase::Established {
                        assert!(ctx.negotiated(), "{ctx:?}");
                    }
                    if ctx.phase == SessionPhase::Closed && !ctx.negotiated() {
                        closed_without_the_pair += 1;
                    }
                    for d in [Direction::A, Direction::B] {
                        let seat = usize::from(d == Direction::B);
                        let was_active = phase_negotiated(ctx.phase)
                            && ctx.lowlatency
                            && ctx.phase == SessionPhase::Established
                            && ctx.open_seen[seat];
                        assert_eq!(ctx.lowlatency_active(d), was_active, "{ctx:?}");
                        let was_headed = phase_negotiated(ctx.phase)
                            && ctx.compression
                            && !ctx.lowlatency
                            && ctx.phase == SessionPhase::Established
                            && ctx.open_seen[seat];
                        assert_eq!(ctx.batch_header_active(d), was_headed, "{ctx:?}");
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked > 10_000, "the sweep must be a sweep: {checked}");
        assert!(
            closed_without_the_pair > 0,
            "the sweep must reach the state whose reported value moved"
        );
    }

    /// The oversize-prefix guard, exercised on the ONLY path that can reach
    /// it. A 2-byte prefix cannot exceed [`MAX_FRAME_PAYLOAD`] by
    /// construction — its type is the cap — so the guard is reachable only
    /// once a lowlatency session has reframed to the untrusted 4-byte `u32`.
    /// Testing it on a `u16` stream would have asserted nothing while reading
    /// as though it had.
    ///
    /// R311y609 — the direction is announced ONCE and then scans. With
    /// recovery switched off (`with_resync_depth(0)`) it is abandoned, which
    /// is the pre-R311y609 behaviour this test asserted before, kept as the
    /// arm that proves the recovery is what acts.
    #[test]
    fn an_oversize_prefix_desynchronises_instead_of_allocating() {
        let ll = || vec![unit_ext(est_ext::LOWLATENCY)];
        let mut s = PassiveSession::new().with_resync_depth(0);
        s.push(Direction::A, &framed(&init_wire(false, ll()), 2));
        s.push(Direction::B, &framed(&init_wire(true, ll()), 2));
        s.push(Direction::A, &framed(&open_wire(false), 2));
        for dir in [Direction::A, Direction::B, Direction::A] {
            s.next_frame(dir).expect("handshake decodes");
        }
        assert_eq!(
            s.context().prefix_width(Direction::A),
            PREFIX_WIDTH_LOWLATENCY,
            "A carried the Open, so A is the direction that went lean"
        );

        // 0x00FF_FFFF = 16 MiB, well past the batch ceiling.
        s.push(Direction::A, &[0xFF, 0xFF, 0xFF, 0x00]);
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::Desynchronised {
                // The two frames already consumed on A: its Init and its Open.
                stream_offset: framed(&init_wire(false, ll()), 2).len()
                    + framed(&open_wire(false), 2).len(),
                reason: DesyncReason::OversizeLength {
                    claimed_len: 0x00FF_FFFF
                },
            }),
            "the guard fires with the offending offset and the length it asked for"
        );
        // Abandoned: more bytes do not revive the direction at depth 0.
        s.push(
            Direction::A,
            &framed(&[wz_codecs::wire_const::T_MID_KEEP_ALIVE], 4),
        );
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::NeedMoreBytes),
            "a desynchronised direction stays abandoned when recovery is off"
        );
        // The announcement is not repeated: a caller that polls must not see
        // the same desynchronisation a thousand times.
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::NeedMoreBytes),
            "the desynchronisation is announced once, not on every call"
        );
        assert_eq!(
            s.resync_accounting(Direction::A).desyncs,
            1,
            "and it is counted once"
        );
        // ...and the OTHER direction is untouched: desync is per-stream.
        //
        // R2789 (open debt 812) — framed at 2, not 4. Only A carried an Open
        // above, so only A went lean; B is still narrow. This fixture said 4
        // because the width used to come from one session-wide phase, and the
        // old premise was baked in HERE as much as in the code — which is why
        // repairing the code turned this line red.
        s.push(
            Direction::B,
            &framed(&[wz_codecs::wire_const::T_MID_KEEP_ALIVE], 2),
        );
        assert!(
            s.next_frame(Direction::B).is_ok(),
            "the peer direction still decodes"
        );
        assert_eq!(
            s.resync_accounting(Direction::B),
            ResyncAccounting::default()
        );
    }

    /// Partial bytes stall rather than mis-decode, and the stall clears when
    /// the rest arrives — the property a streaming capture depends on.
    #[test]
    fn a_split_frame_stalls_then_completes() {
        let wire = framed(&init_wire(false, vec![]), 2);
        let mut s = PassiveSession::new();
        s.push(Direction::A, &wire[..1]);
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::NeedMoreBytes)
        );
        s.push(Direction::A, &wire[1..wire.len() - 1]);
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::NeedMoreBytes),
            "one byte short is still short"
        );
        s.push(Direction::A, &wire[wire.len() - 1..]);
        let f = s.next_frame(Direction::A).expect("now complete");
        assert!(matches!(f.frame, Ok(InboundFrame::Init { .. })));
        assert_eq!(f.stream_offset, 0);
    }

    /// `stream_offset` is ABSOLUTE within the direction, so a capture-side
    /// layer can map a decoded frame back to the byte that carried it. It must
    /// keep counting across consumed frames, not restart per frame.
    #[test]
    fn stream_offsets_are_absolute_within_a_direction() {
        let first = framed(&init_wire(false, vec![]), 2);
        let second = framed(&open_wire(false), 2);
        let mut s = PassiveSession::new();
        s.push(Direction::A, &first);
        s.push(Direction::A, &second);
        let a = s.next_frame(Direction::A).expect("first");
        let b = s.next_frame(Direction::A).expect("second");
        assert_eq!(a.stream_offset, 0);
        assert_eq!(
            b.stream_offset,
            first.len(),
            "the second frame's offset is the first frame's total wire length"
        );
    }

    /// R311y583 (A2) — the layer the tracker used to stop short of. Before
    /// this, `carried` did not exist and every consumer walked the batch
    /// itself.
    #[test]
    fn a_frame_carries_its_batch_decoded() {
        let mut s = established(vec![]);
        let mut batch = oam_record(7);
        batch.extend_from_slice(&oam_record(8));
        s.push(Direction::A, &framed(&frame_wire(0, &batch), 2));

        let f = s.next_frame(Direction::A).expect("frame");
        match f.carried {
            Carried::Batch(b) => {
                assert!(b.is_complete(), "clean batch must not halt: {:?}", b.halt);
                assert_eq!(b.messages.len(), 2);
            }
            other => panic!("expected a decoded batch, got {other:?}"),
        }
    }

    /// A frame is not the only thing on the wire, and the handshake messages
    /// must NOT acquire a phantom empty batch — "carried nothing" and
    /// "carried an empty batch" are different facts.
    #[test]
    fn handshake_frames_carry_nothing() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&init_wire(false, vec![]), 2));
        let f = s.next_frame(Direction::A).expect("init");
        assert!(matches!(f.carried, Carried::Nothing));
    }

    /// A chain across two fragments: the first opens it, the second completes
    /// it and the reassembled bytes are walked as a batch. This is the whole
    /// of the fragment half of A2 — a consumer previously got two opaque
    /// Fragment frames and had to run a dispatcher itself.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_chain_reassembles_into_a_batch() {
        let mut s = established(vec![]);
        // Split ONE OAM record down the middle, so the halves are individually
        // undecodable and only the join can produce a message. A fixture split
        // on a record boundary would pass even if the join never happened.
        let record = oam_record(9);
        let (head, tail) = record.split_at(1);

        s.push(Direction::A, &framed(&fragment_wire(0, true, head), 2));
        let first = s.next_frame(Direction::A).expect("fragment 1");
        assert!(
            matches!(
                first.carried,
                Carried::Fragment {
                    outcome: IngestOutcome::Begun,
                    displaced: None,
                }
            ),
            "expected a chain start, got {:?}",
            first.carried
        );

        s.push(Direction::A, &framed(&fragment_wire(1, false, tail), 2));
        let last = s.next_frame(Direction::A).expect("fragment 2");
        match last.carried {
            Carried::Reassembled {
                batch: b,
                joined,
                displaced: None,
            } => {
                assert!(b.is_complete(), "reassembled batch halted: {:?}", b.halt);
                assert_eq!(b.messages.len(), 1);
                // R2706 — the buffer the spans index into travelled with them,
                // and it is the JOINED payload rather than either fragment's
                // slice: without this the assertion above holds over a variant
                // that kept an empty buffer beside a real parse.
                assert_eq!(
                    joined.len(),
                    b.spans.iter().map(|(_, len)| len).sum::<usize>() + b.unparsed_bytes,
                    "the joined buffer must account for every parsed byte"
                );
            }
            other => panic!("expected a reassembled batch, got {other:?}"),
        }
    }

    /// R311y594 — a chain that never completes EXPIRES once the clock passes
    /// its window, and the expiry is COUNTED.
    ///
    /// The half-chain is left open deliberately: this is the live-tap shape,
    /// where the second fragment never arrives and the quota alone would hold
    /// the slot for as long as the reader runs.
    #[cfg(feature = "reassembly")]
    #[test]
    fn an_abandoned_chain_expires_once_the_observed_clock_passes_the_window() {
        let mut s = establish(PassiveSession::with_reassembly_window(5_000), vec![]);
        let record = oam_record(9);
        let (head, _) = record.split_at(1);

        s.push(Direction::A, &framed(&fragment_wire(0, true, head), 2));
        s.next_frame(Direction::A).expect("fragment 1");

        // The deadline was armed at the clock's value when the chain opened,
        // which is 0 — nothing has advanced it yet.
        assert_eq!(
            s.observe_at(5_000),
            0,
            "a whole millisecond of the window may still be running"
        );
        assert_eq!(s.observe_at(5_001), 1, "the window has passed whole");
        assert_eq!(
            s.observe_at(60_000),
            0,
            "an expired chain is gone, not expired again on every sweep"
        );
        assert_eq!(s.now_ms(), 60_000);
    }

    /// The CONTROL that keeps the test above from passing on an expiry that
    /// fires unconditionally: the default constructor's window is unreachable,
    /// so the same abandoned chain survives a clock advanced past any deadline
    /// a caller could have meant.
    ///
    /// This is also the compatibility claim — every pre-R311y594 consumer built
    /// with `new()` and none of them acquired an expiry by upgrading.
    #[cfg(feature = "reassembly")]
    #[test]
    fn the_default_observer_has_no_reachable_deadline() {
        let mut s = established(vec![]);
        let record = oam_record(9);
        let (head, _) = record.split_at(1);

        s.push(Direction::A, &framed(&fragment_wire(0, true, head), 2));
        s.next_frame(Direction::A).expect("fragment 1");

        assert_eq!(
            s.observe_at(u64::MAX - 1),
            0,
            "the default window is unreachable, so nothing may expire"
        );
    }

    /// A capture that starts mid-session has no InitAck, so the SN resolution
    /// is unknown and the observer says so instead of picking a mask. A
    /// defaulted mask reads a wraparound as a gap or the reverse, and either
    /// verdict would look decisive.
    ///
    /// The chain router is told the ring is unknown, so a chain is followed on
    /// steps of plain `+1` and a step it cannot judge ends it: the fragment that
    /// showed the step is the one `FragmentWithoutResolution`. The sequence-number
    /// verdict on every one of them stays `without_resolution`.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_without_an_observed_initack_is_followed_or_named_never_guessed() {
        let mut s = PassiveSession::new();
        assert_eq!(s.context().sn_mask(), None);
        for (sn, more) in [(0u64, true), (1, true), (3, true)] {
            s.push(Direction::A, &framed(&fragment_wire(sn, more, b"x"), 2));
        }
        let begun = s.next_frame(Direction::A).expect("fragment");
        assert!(
            matches!(
                begun.carried,
                Carried::Fragment {
                    outcome: IngestOutcome::Begun,
                    ..
                }
            ),
            "got {:?}",
            begun.carried
        );
        let continued = s.next_frame(Direction::A).expect("fragment");
        assert!(
            matches!(
                continued.carried,
                Carried::Fragment {
                    outcome: IngestOutcome::Continued,
                    ..
                }
            ),
            "a step of one needs no ring: {:?}",
            continued.carried
        );
        let ended = s.next_frame(Direction::A).expect("fragment");
        assert!(
            matches!(ended.carried, Carried::FragmentWithoutResolution),
            "a step of two is one only a ring could judge: {:?}",
            ended.carried
        );
        for f in [&begun, &continued, &ended] {
            assert_eq!(
                f.sn_verdict,
                Some(SnVerdict::WithoutResolution),
                "following a chain is not a verdict on the sequence number"
            );
        }
        assert_eq!(s.sn_accounting(Direction::A).without_resolution, 3);
        assert_eq!(
            s.context().sn_mask(),
            None,
            "and the ring is still not guessed"
        );
    }

    /// R311y583 (A5) — the InitAck's size parameters ARE the session's, and
    /// the observer reads them off the ACK rather than folding both Inits.
    #[test]
    fn the_initack_supplies_the_size_parameters() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&init_wire(false, vec![]), 2));
        s.next_frame(Direction::A).expect("syn");
        assert!(
            s.context().caps.is_none(),
            "a SYN alone must not settle the size parameters"
        );
        s.push(Direction::B, &framed(&init_wire(true, vec![]), 2));
        s.next_frame(Direction::B).expect("ack");
        let caps = s.context().caps.expect("the ACK settles them");
        // The fixture sends no S-bit fields, so these are the wire defaults
        // `decode_wire_caps` applies, not values this test invented.
        assert_eq!(caps.seq_num_res, 2);
        assert_eq!(caps.batch_size, 65535);
        assert_eq!(
            s.context().sn_mask(),
            Some(crate::sn::wire::mask_from_res(2))
        );
    }

    /// The flow's protocol version is the initiator's claim until the acceptor
    /// answers, and the acceptor's word from then on; before any Init it is
    /// `None`.
    #[test]
    fn the_context_reports_the_version_the_handshake_announced() {
        let mut s = PassiveSession::new();
        assert_eq!(s.context().version, None, "no Init has been seen");
        s.push(
            Direction::A,
            &framed(&init_wire_versioned(false, 0x09, vec![]), 2),
        );
        s.next_frame(Direction::A).expect("syn");
        assert_eq!(
            s.context().version,
            Some(0x09),
            "the claim stands until the acceptor has answered"
        );
        s.push(
            Direction::B,
            &framed(&init_wire_versioned(true, 0x09, vec![]), 2),
        );
        s.next_frame(Direction::B).expect("ack");
        assert_eq!(s.context().version, Some(0x09));
    }

    /// An Init announcing a version this reader does not read is a record whose
    /// decode is refused with the version it announced, and it folds nothing:
    /// not the version, not the phase, not a zid. Zero is refused like any other
    /// foreign version, which is what keeps a run of zero bytes from reading as a
    /// handshake.
    #[test]
    fn an_init_of_a_foreign_version_is_refused_with_its_version_and_folds_nothing() {
        for version in [0x08, 0x00, 0x0a] {
            let mut s = PassiveSession::new();
            s.push(
                Direction::A,
                &framed(&init_wire_versioned(false, version, vec![]), 2),
            );
            let frame = s.next_frame(Direction::A).expect("a record");
            assert!(
                matches!(
                    frame.frame,
                    Err(InboundParseError::ForeignVersion { version: v }) if v == version
                ),
                "{:?}",
                frame.frame
            );
            assert_eq!(s.context().version, None);
            assert_eq!(s.context().phase, SessionPhase::Unseen);
            // What the decode read of it before the refusal is kept as one
            // fact: an InitSyn of that version, its zid, alone in its unit.
            let foreign = frame
                .foreign_version
                .as_ref()
                .expect("the refused message's facts");
            assert_eq!(foreign.version, version);
            assert_eq!(
                foreign.kind,
                crate::foreign_version::VersionBearing::InitSyn
            );
            assert!(foreign.zid.is_some());
            assert!(foreign.whole, "the Init is its unit's only message");
        }
    }

    /// A message of THIS reader's version carries no foreign facts, and a
    /// foreign Init that does not take its whole unit is not alone in it.
    #[test]
    fn foreign_facts_belong_to_a_refused_message_alone_in_its_unit() {
        let mut s = PassiveSession::new();
        s.push(
            Direction::A,
            &framed(&init_wire_versioned(false, 0x09, vec![]), 2),
        );
        let own = s.next_frame(Direction::A).expect("a record");
        assert!(own.frame.is_ok() && own.foreign_version.is_none());

        let mut unit = init_wire_versioned(false, 0x08, vec![]);
        unit.push(wz_codecs::wire_const::T_MID_KEEP_ALIVE);
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&unit, 2));
        let front = s.next_frame(Direction::A).expect("the Init at the front");
        assert!(
            front.foreign_version.as_ref().is_some_and(|f| !f.whole),
            "a byte follows it in its unit: {:?}",
            front.foreign_version
        );
    }

    /// An acceptor's answer seen FIRST is not replaced by a claim seen after
    /// it: a capture can begin on the acceptor's side, and which Init arrived
    /// first must not decide which word the flow reports.
    #[test]
    fn a_claim_seen_after_the_acceptors_word_does_not_replace_it() {
        let mut s = PassiveSession::new();
        s.push(
            Direction::B,
            &framed(&init_wire_versioned(true, 0x09, vec![]), 2),
        );
        s.next_frame(Direction::B).expect("ack");
        s.push(
            Direction::A,
            &framed(&init_wire_versioned(false, 0x08, vec![]), 2),
        );
        s.next_frame(Direction::A).expect("syn");
        assert_eq!(s.context().version, Some(0x09));
    }

    /// R311y585 (A4) — the tables are FOLDED by the observer, not merely
    /// available to it. Without this leg `KeyexprTables` would be a library
    /// with no caller, which is the exact criticism A2 was written for.
    ///
    /// R311y713 — gated on BOTH features it uses, not on one of them. The
    /// tables are `all(dissect, codec-declare)` and this asked for
    /// `codec-declare` alone, so any selection carrying the second without the
    /// first failed to compile the test build. Found by `cargo clippy -p
    /// wz-capture -p wz-session-core`, a selection no lane makes: the arms
    /// C1bn does make each happened to carry both or neither.
    #[cfg(all(feature = "dissect", feature = "codec-declare"))]
    #[test]
    fn a_declare_inside_a_frame_populates_the_keyexpr_tables() {
        use crate::passive_keyexpr::Resolved;
        use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
        use wz_codecs::wireexpr_local::WireexprLocalOwned;

        let path = "demo/robots/";
        let keyexpr = WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: 0,
                suffix_len: Some(path.len() as u64).into(),
                suffix: Some(crate::codec_owned::owned_string(path).expect("fits")).into(),
            }),
        };
        // The headers carry the wire MIDs, and `Default` is what bakes them
        // (`out/wz-codecs/declare.rs` variant-default-uniformity). Writing 0
        // here is what the first version of this fixture did: the batch still
        // decoded, as an `Unknown` record, and the table stayed empty — which
        // is why the batch assertion below counts the messages instead of
        // merely matching the arm.
        let declare: crate::transport_profile::owned::DeclareOwned =
            crate::transport_profile::owned::DeclareOwned {
                // The MID ALONE: `Default`'s header also carries flags (I / Z),
                // and announcing an ext chain that `extensions: None` then does
                // not write leaves the decoder reading the next record's bytes as
                // a chain. Masking to the MID is what makes this one record.
                header: wz_codecs::lent::Declare::default().header & 0x1F,
                interest_id: Default::default(),
                extensions: Default::default(),
                body: crate::transport_profile::owned::DeclareOwnedVariant::CodecZenohDeclKexpr(
                    wz_codecs::decl_kexpr::DeclKexprOwned {
                        // N (`0x20`) announces the wireexpr's SUFFIX. The parent header
                        // carries it, not the wireexpr, so leaving it clear makes
                        // the encoder write the id and DROP the suffix — which the
                        // first version of this fixture did, and the trailing
                        // "demo/robots/" bytes then decoded as a second, Unknown
                        // record.
                        header: wz_codecs::lent::DeclKexpr::default().header | 0x20,
                        id: 42,
                        keyexpr,
                        // R311y804: the body's own Z-gated chain, absent here for the
                        // reason the header comment above already gives.
                        extensions: Default::default(),
                    },
                ),
            };
        // Through the real encoder, so the fixture is a batch wz could have
        // emitted rather than a byte string that happens to parse.
        let record = declare
            .try_as_borrowed()
            .expect("owned -> borrowed")
            .encode_to_vec();

        let mut s = established(vec![]);
        assert!(s.keyexprs().is_empty(Direction::A));
        s.push(Direction::A, &framed(&frame_wire(0, &record), 2));
        let f = s.next_frame(Direction::A).expect("frame");
        match &f.carried {
            Carried::Batch(b) => assert_eq!(
                b.messages.len(),
                1,
                "the Declare must decode as exactly one record: {:?}",
                b.halt
            ),
            other => panic!("expected a batch, got {other:?}"),
        }

        assert_eq!(s.keyexprs().len(Direction::A), 1);
        // A later Push from the SAME direction, local-rooted on that id.
        let later = WireexprOwned {
            body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                id: 42,
                suffix_len: Some(6).into(),
                suffix: Some(crate::codec_owned::owned_string("1/pose").expect("fits")).into(),
            }),
        };
        assert_eq!(
            s.keyexprs().resolve(Direction::A, &later),
            Resolved::Literal(alloc::string::String::from("demo/robots/1/pose"))
        );
    }

    /// R311y585 (A5) — the negotiated ceiling gets a consumer, and the
    /// control leg is what makes it mean anything: the SAME frame is not a
    /// violation when the ceiling is large, and is one when it is small.
    #[test]
    fn a_frame_over_the_negotiated_batch_size_is_flagged_not_dropped() {
        // The fixture InitAck advertises no S-bit fields, so the ceiling is
        // the wire default 65535 and nothing can exceed it.
        let mut wide = established(vec![]);
        assert_eq!(wide.context().batch_size(), Some(65535));
        let payload = alloc::vec![0x5Au8; 64];
        wide.push(Direction::A, &framed(&frame_wire(0, &payload), 2));
        let f = wide.next_frame(Direction::A).expect("frame");
        assert!(
            !f.exceeds_negotiated_batch,
            "a frame well under the ceiling must not be flagged"
        );

        // Now the same frame against a session whose acceptor agreed to 16.
        let mut narrow = PassiveSession::new();
        narrow.context.caps = Some(crate::peer_init_caps::PeerInitCaps {
            seq_num_res: 2,
            req_id_res: 2,
            batch_size: 16,
        });
        narrow.push(Direction::A, &framed(&frame_wire(0, &payload), 2));
        let g = narrow.next_frame(Direction::A).expect("frame");
        assert!(
            g.exceeds_negotiated_batch,
            "a frame past the ceiling the acceptor agreed to is a violation"
        );
    }

    /// Before an InitAck there is no ceiling, so there is nothing to exceed.
    /// Guessing one and reporting a violation against it would be worse than
    /// reporting none.
    #[test]
    fn an_unknown_ceiling_cannot_be_exceeded() {
        let mut s = PassiveSession::new();
        assert_eq!(s.context().batch_size(), None);
        s.push(Direction::A, &framed(&init_wire(false, vec![]), 2));
        let f = s.next_frame(Direction::A).expect("init");
        assert!(!f.exceeds_negotiated_batch);
    }

    // ─── R311y609 — desynchronisation: detection, then recovery ───

    /// A body that opens with a byte no transport header can be. All-zero
    /// after the first byte, so every candidate offset INSIDE it reads a
    /// zero-length prefix and is refuted for good — which makes the
    /// resynchronisation scan below deterministic instead of data-dependent.
    fn bogus_frame(header: u8) -> Vec<u8> {
        let mut body = vec![header];
        body.extend_from_slice(&[0u8; 20]);
        framed(&body, 2)
    }

    /// THE DEFECT R311y609 CLOSES, stated as the thing that used to happen.
    ///
    /// A stream read at the wrong boundary frames arbitrary payload bytes, and
    /// `parse_inbound` answers `Unknown { mid }` for 25 of the 32 MID values —
    /// an `Ok`. Nothing above the framing could tell a wrong boundary from a
    /// message this build cannot name, so the reader walked the whole capture
    /// misframed, reporting confident nonsense. The first assertion is that
    /// old behaviour, which still holds one layer down; the second is the
    /// layer that now refuses it.
    #[test]
    fn a_body_that_cannot_be_a_transport_header_desynchronises_rather_than_decoding() {
        // 0x1F is not a transport MID, and the decoder says so with an `Ok`.
        assert!(matches!(
            parse_inbound(&[0x1F, 0xAA, 0xBB]),
            Ok(InboundFrame::Unknown { mid: 0x1F })
        ));

        let mut s = PassiveSession::new();
        s.push(Direction::A, &bogus_frame(0x1F));
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::Desynchronised {
                stream_offset: 0,
                reason: DesyncReason::ImplausibleHeader { header: 0x1F },
            }),
            "the boundary is judged before the body is trusted"
        );
        assert_eq!(s.resync_accounting(Direction::A).desyncs, 1);
    }

    /// The detector fires on the HEADER, which arrives with the prefix, not
    /// after the body. A wrong 2-byte prefix routinely frames tens of
    /// kilobytes; a reader that waited for them would begin its scan far past
    /// the boundary it is looking for.
    #[test]
    fn the_boundary_is_judged_before_the_body_has_arrived() {
        let mut s = PassiveSession::new();
        // Prefix claims 60000 bytes; only the prefix and one header byte are
        // pushed.
        s.push(Direction::A, &[0x60, 0xEA, 0x1F]);
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::Desynchronised {
                stream_offset: 0,
                reason: DesyncReason::ImplausibleHeader { header: 0x1F },
            }),
            "3 bytes are enough to refuse a 60002-byte frame"
        );
    }

    /// The first unit of a stream is an Init, so an empty one there is a
    /// boundary error.
    #[test]
    fn a_zero_length_prefix_desynchronises() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &[0x00, 0x00, 0x04]);
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::Desynchronised {
                stream_offset: 0,
                reason: DesyncReason::EmptyFrame,
            })
        );
    }

    /// Past a stream's first unit, an empty batch is one a sender wrote for a
    /// chain it gave up: the reader passes over it and reads the unit behind it
    /// in the same call, at either prefix width. Turned red by a reader that
    /// takes it for a lost boundary, or that waits for more bytes after it.
    #[test]
    fn an_empty_batch_is_passed_over_and_the_unit_behind_it_is_read() {
        for (exts, width) in [
            (vec![], PREFIX_WIDTH_UNIVERSAL),
            (vec![unit_ext(est_ext::LOWLATENCY)], PREFIX_WIDTH_LOWLATENCY),
        ] {
            let mut s = established(exts);
            let empty = framed(&[], width);
            let last = framed(&[wz_codecs::wire_const::T_MID_KEEP_ALIVE], width);
            s.push(Direction::A, &[&empty[..], &empty, &last].concat());
            let f = s
                .next_frame(Direction::A)
                .expect("the unit behind two empty batches");
            assert!(matches!(f.frame, Ok(InboundFrame::KeepAlive { .. })));
            assert_eq!(f.prefix_width, width, "CONTROL: the width of this link");
            assert_eq!(f.resync, None);
            assert_eq!(
                s.resync_accounting(Direction::A),
                ResyncAccounting::default()
            );
            s.push(Direction::A, &empty);
            assert_eq!(
                s.next_frame(Direction::A).err(),
                Some(PassiveStall::NeedMoreBytes),
                "an empty batch is no record"
            );
        }
    }

    /// On a stream whose batches carry a `BatchHeader`, the batch of no message
    /// is that byte alone, passed over in the same way, and a body of nothing at
    /// all is a lost boundary, as zenoh refuses it (`Batch header not present`).
    /// Turned red by a reader that waits for more bytes behind the header alone,
    /// or that passes over the body of nothing.
    #[test]
    fn a_batch_header_alone_is_passed_over_and_a_body_without_one_is_not() {
        let mut s = established(vec![unit_ext(est_ext::COMPRESSION)]);
        let alone = framed(&[0x00], 2);
        s.push(
            Direction::A,
            &[&alone[..], &framed(&headed_frame(0), 2)].concat(),
        );
        let f = s
            .next_frame(Direction::A)
            .expect("the unit behind the header alone");
        assert!(matches!(f.frame, Ok(InboundFrame::Frame { sn: 0, .. })));
        assert_eq!(s.resync_accounting(Direction::A).desyncs, 0);
        s.push(Direction::A, &framed(&[], 2));
        assert!(matches!(
            s.next_frame(Direction::A),
            Err(PassiveStall::Desynchronised {
                reason: DesyncReason::EmptyFrame,
                ..
            })
        ));
    }

    /// THE RECOVERY. A capture with a hole desynchronises, scans, and resumes
    /// at the true boundary — reporting how far it skipped and on how much
    /// evidence, so the hole is visible rather than silently closed.
    #[test]
    fn a_desynchronised_stream_resumes_at_the_true_boundary() {
        let good: Vec<Vec<u8>> = (0..DEFAULT_RESYNC_DEPTH as u64)
            .map(|i| framed(&frame_wire(i, &oam_record(i)), 2))
            .collect();
        let bogus = bogus_frame(0x1F);

        let mut s = PassiveSession::new();
        s.push(Direction::A, &bogus);
        assert!(s.next_frame(Direction::A).is_err(), "desynchronises");
        for g in &good {
            s.push(Direction::A, g);
        }
        let f = s
            .next_frame(Direction::A)
            .expect("the scan finds the boundary");
        assert_eq!(
            f.resync,
            Some(StreamResync {
                desync_offset: 0,
                reason: DesyncReason::ImplausibleHeader { header: 0x1F },
                resumed_offset: bogus.len(),
                skipped: bogus.len(),
                confirmed: DEFAULT_RESYNC_DEPTH,
            }),
            "the recovery names the hole it stepped over"
        );
        assert!(
            matches!(f.frame, Ok(InboundFrame::Frame { sn: 0, .. })),
            "and the frame it resumed on is the real one"
        );
        // The rest of the stream decodes normally, and carries no resync.
        for expect in 1..DEFAULT_RESYNC_DEPTH as u64 {
            let f = s.next_frame(Direction::A).expect("continues");
            assert_eq!(f.resync, None, "the recovery is reported once");
            assert!(matches!(f.frame, Ok(InboundFrame::Frame { sn, .. }) if sn == expect));
        }
        let acc = s.resync_accounting(Direction::A);
        assert_eq!(
            acc,
            ResyncAccounting {
                desyncs: 1,
                recoveries: 1,
                skipped_bytes: bogus.len() as u64,
            }
        );
    }

    /// The scan will not resume on THIN evidence: one frame short of the depth
    /// is still a stall, and the frame that completes the chain is what
    /// releases it. Without this the depth would be a decoration — a scan that
    /// accepted whatever was buffered would pass the test above too.
    #[test]
    fn a_resync_needs_its_whole_chain_before_it_resumes() {
        let good: Vec<Vec<u8>> = (0..DEFAULT_RESYNC_DEPTH as u64)
            .map(|i| framed(&frame_wire(i, &oam_record(i)), 2))
            .collect();
        let mut s = PassiveSession::new();
        s.push(Direction::A, &bogus_frame(0x1F));
        assert!(s.next_frame(Direction::A).is_err());

        for (i, g) in good.iter().enumerate() {
            s.push(Direction::A, g);
            if i + 1 < DEFAULT_RESYNC_DEPTH {
                assert_eq!(
                    s.next_frame(Direction::A).err(),
                    Some(PassiveStall::NeedMoreBytes),
                    "{} of {DEFAULT_RESYNC_DEPTH} frames is not a boundary",
                    i + 1
                );
            }
        }
        assert!(
            s.next_frame(Direction::A).is_ok(),
            "the last frame of the chain releases the scan"
        );
    }

    /// A candidate that failed for LACK OF BYTES is not refuted, and the scan
    /// cursor must park on it rather than step past. The arm that shows it: a
    /// boundary whose confirming chain arrives one byte at a time — a scan
    /// that advanced past viable offsets would have walked off the true one
    /// long before the bytes that prove it.
    #[test]
    fn the_scan_cursor_parks_on_a_viable_candidate_rather_than_stepping_past() {
        let good: Vec<u8> = (0..DEFAULT_RESYNC_DEPTH as u64)
            .flat_map(|i| framed(&frame_wire(i, &oam_record(i)), 2))
            .collect();
        let mut s = PassiveSession::new();
        s.push(Direction::A, &bogus_frame(0x1F));
        assert!(s.next_frame(Direction::A).is_err());
        for byte in &good {
            s.push(Direction::A, &[*byte]);
            let _ = s.next_frame(Direction::A);
        }
        let acc = s.resync_accounting(Direction::A);
        assert_eq!(
            acc.recoveries, 1,
            "the boundary is still found byte by byte"
        );
    }

    /// R311y611 (§1.4b) — THE TWO LISTS A STREAM READER CONSULTS, PINNED
    /// AGAINST EACH OTHER.
    ///
    /// A stream reader asks two different questions of the same byte, and only
    /// one of them exists on a datagram link: `parse_inbound` asks "what
    /// message is this", and `is_credible_transport_header` asks "could a
    /// conforming sender have written this at all". Nothing compared them, and
    /// they disagree on FOURTEEN of the 256 values.
    ///
    /// Every one of the fourteen is a known MID with a RESERVED bit set — the
    /// decoder dispatches on `header & 0x1F` and ignores those bits, exactly as
    /// zenoh's own decoder does, while the gate refuses the byte. This test
    /// exists to say that the asymmetry is DELIBERATE and to catch it moving:
    /// the stream reader loses such a frame and NAMES the loss
    /// (`DesyncReason::ImplausibleHeader` plus a `StreamResync` counting the
    /// skip), which is the honest half; a datagram reader decodes it and
    /// reports the bits in [`PassiveFrame::reserved_header_bits`], which is the
    /// other half. Relaxing the gate to close the gap was TRIED and measured:
    /// it costs recoveries on the unannounced path, because acceptance goes
    /// from 42 of 256 to 56.
    ///
    /// A SECOND class of disagreement joined when `parse_inbound` learned
    /// transport OAM: eight more values, named by the decoder and refused by
    /// the gate, and refused for a different reason — `0x00` is the weakest
    /// byte in the space to resume a lost stream on, and admitting it was
    /// measured to take the resync scan's worst trial from 42% recovered to 0%
    /// at 8192 bytes of noise. The assertion below PARTITIONS the two classes
    /// rather than widening the count, because a single number would let
    /// either reason drift into the other's slot.
    #[test]
    // R311y631 (§7.10) — `reassembly` joined the list because the ASSERTION
    // reads it. `is_credible_transport_header` accepts `T_MID_FRAGMENT`
    // (`0x06`) unconditionally, and the arm of `parse_inbound` that names it is
    // gated on `reassembly`; without the feature the byte is credible and
    // `Unknown`, and this test fails on eight values for a reason that has
    // nothing to do with what it is about. Its guard has to select every
    // feature its claim depends on, not most of them — the same rule this
    // workspace applies to a negative arm's `#[cfg]`.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-keep-alive",
        feature = "reassembly"
    ))]
    fn the_header_gate_and_the_decoder_disagree_on_reserved_bits_and_on_oam() {
        use crate::inbound::InboundFrame;
        use wz_codecs::wire_const::{is_credible_transport_header, reserved_transport_flags};

        let mut refused_but_named = alloc::vec![];
        let mut accepted_but_unnamed = alloc::vec![];
        for header in 0u8..=255 {
            // A bare header is enough: `parse_inbound` answers
            // `Unknown { mid }` for a MID it does not dispatch, and anything
            // else — a decode error included — means it RECOGNISED the MID.
            let named = !matches!(parse_inbound(&[header]), Ok(InboundFrame::Unknown { .. }));
            match (is_credible_transport_header(header), named) {
                (false, true) => refused_but_named.push(header),
                (true, false) => accepted_but_unnamed.push(header),
                _ => {}
            }
        }
        assert!(
            accepted_but_unnamed.is_empty(),
            "with every codec compiled, a byte the gate calls credible must be \
             a byte this build can name: {accepted_but_unnamed:02X?}"
        );
        // The refusals split into TWO classes with two different reasons, and
        // partitioning them here is what keeps the second from being read as a
        // wider version of the first.
        let (oam, reserved_bits): (Vec<u8>, Vec<u8>) = refused_but_named
            .into_iter()
            .partition(|h| h & 0x1F == wz_codecs::wire_const::T_MID_OAM);
        assert_eq!(
            reserved_bits.len(),
            14,
            "4 CLOSE + 6 KEEP_ALIVE + 4 FRAME, each with a bit its MID does \
             not define: {reserved_bits:02X?}"
        );
        for header in reserved_bits {
            let reserved = reserved_transport_flags(header)
                .expect("a named MID is a known MID, so the mask exists");
            assert_ne!(
                reserved, 0,
                "{header:#04x} is refused for a reason other than a reserved \
                 bit — the gate and the decoder have drifted on something this \
                 test does not describe"
            );
        }
        // The SECOND class: transport OAM. All eight of its header bytes are
        // named by the decoder and refused by the gate, and unlike the
        // fourteen above the reason is not a reserved bit — the MID is absent
        // from `transport_flag_mask` on purpose, because `0x00` is the weakest
        // byte in the space to RESUME a lost stream on. The price of admitting
        // it was measured (`wz_codecs::wire_const`'s
        // `oam_is_a_transport_mid_this_gate_still_refuses`): the worst trial of
        // the resync scan below fell from 42% recovered to 0% at 8192 bytes of
        // noise.
        //
        // Eight, not six: the reserved 0b11 encoding is named too, because the
        // decoder REFUSES it and a refusal is a recognition — see
        // `InboundParseError::ReservedEncoding`.
        assert_eq!(
            oam.len(),
            8,
            "every OAM header must be named and refused, not some of them: \
             {oam:02X?}"
        );
        for header in oam {
            assert_eq!(
                reserved_transport_flags(header),
                None,
                "{header:#04x} has a flag mask, so it is in the gate's table \
                 after all and this partition is describing the wrong thing"
            );
        }
    }

    /// R311y611 (§1.4b) — and the datagram path REPORTS the bits it decodes
    /// past, which before this round nothing did.
    #[test]
    fn a_datagram_reports_the_reserved_header_bits_it_decoded_past() {
        let mut s = PassiveSession::new();
        // KEEP_ALIVE defines no flag but Z, so 0x40 is reserved.
        let clean = sole(s.next_datagram(Direction::A, &[crate::wire_const::T_MID_KEEP_ALIVE], 0));
        assert_eq!(clean.reserved_header_bits, 0, "the control arm");
        assert!(clean.frame.is_ok());

        let odd = sole(s.next_datagram(
            Direction::A,
            &[crate::wire_const::T_MID_KEEP_ALIVE | 0x40],
            0,
        ));
        assert_eq!(
            odd.reserved_header_bits, 0x40,
            "the peer set a bit this wire-spec vintage does not define, and \
             the frame decodes anyway — so the bit is the only evidence"
        );
        assert!(
            odd.frame.is_ok(),
            "reporting it must not turn a decodable message into an error: \
             zenoh's own decoder ignores the bit"
        );
    }

    /// R311y630 (§14.1) — THE OBSERVER'S HALF of the mandatory-extension rule.
    ///
    /// A participant refuses such a frame and the link goes down; a capture
    /// reader must still decode it AND say what is wrong with it, because
    /// "this frame carries a mandatory extension nothing defines" is the whole
    /// explanation for a session that keeps dying and is the one sentence
    /// neither implementation's own logs will produce for the person holding
    /// the capture.
    ///
    /// Two arms, and the control one is the discriminator: an analyzer that
    /// simply refused every unrecognised extension would satisfy the first
    /// assertion and would ALSO flag the non-mandatory chains zenoh and pico
    /// both skip — which is most real traffic.
    #[test]
    #[cfg(feature = "codec-keep-alive")]
    fn a_datagram_reports_the_undefined_mandatory_extension_it_decoded() {
        let mut s = PassiveSession::new();
        // KEEP_ALIVE + Z, then one ext: id 0x4, UNIT, chain terminator.
        let header = crate::wire_const::T_MID_KEEP_ALIVE | crate::wire_const::FLAG_T_Z;

        let clean = sole(s.next_datagram(Direction::A, &[header, 0x04], 0));
        assert_eq!(clean.undefined_mandatory_ext, None, "the control arm");
        assert!(clean.frame.is_ok());
        assert_eq!(s.undefined_mandatory_exts(Direction::A), 0);

        // The same extension with the mandatory marker set.
        let flagged = sole(s.next_datagram(Direction::A, &[header, 0x14], 0));
        assert_eq!(
            flagged.undefined_mandatory_ext,
            Some(0x14),
            "the peer marked an extension mandatory that KEEP_ALIVE's space \
             does not define — both upstreams refuse the message on that"
        );
        assert!(
            flagged.frame.is_ok(),
            "reporting it must not cost the analyzer the DECODE: the observer's \
             contribution is naming the fault, not repeating the refusal"
        );
        assert_eq!(s.undefined_mandatory_exts(Direction::A), 1);
        assert_eq!(
            s.undefined_mandatory_exts(Direction::B),
            0,
            "the counter is per direction"
        );
    }

    /// A capture of a peer that names a zero zid in its InitSyn still dissects: a participant
    /// refuses the message, and the observer reads it, keeps its row and says why on it. The
    /// control is the same InitSyn naming a zid.
    #[test]
    #[cfg(feature = "codec-init-body")]
    fn an_init_naming_a_zero_zid_is_read_and_reported_on_its_row() {
        let init = |zid: u8| [crate::wire_const::T_MID_INIT, 0x09, 0x01, zid];
        let mut s = PassiveSession::new();
        let named = sole(s.next_datagram(Direction::A, &init(0xAA), 0));
        assert!(named.frame.is_ok());
        assert!(!named.names_no_zid, "the control arm");

        let mut s = PassiveSession::new();
        let zero = sole(s.next_datagram(Direction::A, &init(0x00), 0));
        assert!(
            zero.frame.is_ok(),
            "the observer reads the message a participant refuses"
        );
        assert!(zero.names_no_zid);
        assert!(crate::inbound::parse_inbound(&init(0x00)).is_err());
    }

    /// R311y610 (§4.1) — the SOURCE says it lost bytes, and that is evidence
    /// this reader could never have derived from the bytes themselves.
    ///
    /// Announced at a boundary that is in fact intact, so the scan confirms
    /// offset 0 and skips nothing: the point is that the reason survives to the
    /// frame that resumes, because a consumer told "the framing restarted here"
    /// acts differently depending on whether the capture lost bytes or this
    /// reader mis-read them.
    #[test]
    fn a_gap_the_source_reports_desynchronises_the_direction_it_names() {
        let good: Vec<u8> = (0..DEFAULT_RESYNC_DEPTH as u64)
            .flat_map(|i| framed(&frame_wire(i, &oam_record(i)), 2))
            .collect();
        let mut s = PassiveSession::new();
        assert!(
            s.note_gap(Direction::A, 37),
            "the first announcement is what desynchronises"
        );
        assert!(
            !s.note_gap(Direction::A, 11),
            "a second hole inside the same scan must not restate the offset"
        );
        assert_eq!(
            s.resync_accounting(Direction::A).desyncs,
            1,
            "one scan, not one per hole"
        );
        // The OTHER direction is untouched: a hole is a property of one
        // half-connection, and both share this session's context.
        assert_eq!(s.resync_accounting(Direction::B).desyncs, 0);
        assert!(matches!(
            s.next_frame(Direction::B),
            Err(PassiveStall::NeedMoreBytes)
        ));

        s.push(Direction::A, &good);
        let frame = s.next_frame(Direction::A).expect("the chain confirms 0");
        let resync = frame.resync.expect("the resumption is reported");
        assert_eq!(
            (resync.desync_offset, resync.resumed_offset, resync.skipped),
            (0, 0, 0),
            "the announced boundary was intact, so nothing is stepped over"
        );
        assert_eq!(
            resync.reason,
            DesyncReason::CaptureGap { bytes_missing: 37 },
            "the FIRST hole's size, and it is not an inference"
        );
    }

    /// R311y610 (§4.3) — the scan's memory bound, which had no test.
    ///
    /// [`RESYNC_SCAN_WINDOW`] is a GUARANTEE: any run of that many received
    /// bytes contains a real frame boundary, so a scan that crosses it without
    /// confirming one cannot recover those bytes and drops them. Reaching the
    /// branch needs a scan that refutes 64 KiB, and every corpus built from
    /// plausible bytes recovers long before that — so this one refuses at every
    /// offset by construction: a zero length prefix is refuted whatever follows
    /// it, so a run of zeros has no viable candidate anywhere in it.
    #[test]
    fn a_scan_that_confirms_nothing_drops_the_bytes_it_cannot_frame() {
        let noise = alloc::vec![0u8; RESYNC_SCAN_WINDOW + 4096];
        let mut s = PassiveSession::new();
        assert!(s.note_gap(Direction::A, 0));
        s.push(Direction::A, &noise);
        assert!(matches!(
            s.next_frame(Direction::A),
            Err(PassiveStall::NeedMoreBytes)
        ));
        assert_eq!(
            s.buffered(Direction::A),
            RESYNC_SCAN_WINDOW + 1,
            "the unframeable bytes past the window are dropped, not retained \
             — and the ONE extra is the last byte, which is short of a length \
             prefix and so unresolved rather than refuted, which is exactly \
             the distinction the cursor is not allowed to blur"
        );

        // And the drop is VISIBLE: the recovery names every byte it stepped
        // over, including the ones no longer held.
        let good: Vec<u8> = (0..DEFAULT_RESYNC_DEPTH as u64)
            .flat_map(|i| framed(&frame_wire(i, &oam_record(i)), 2))
            .collect();
        s.push(Direction::A, &good);
        let frame = s.next_frame(Direction::A).expect("the chain confirms");
        let resync = frame.resync.expect("the resumption is reported");
        assert_eq!(
            resync.skipped,
            noise.len(),
            "skipped counts the dropped bytes too, or the accounting would \
             lose exactly what memory did"
        );
        assert_eq!(
            s.resync_accounting(Direction::A).skipped_bytes,
            noise.len() as u64
        );
    }

    /// THE MEASUREMENT THE DEFAULT DEPTH IS CHOSEN FROM.
    ///
    /// The question is not "does the scan accept noise" but "given `noise`
    /// bytes between the desynchronisation and the true boundary, does it land
    /// ON the boundary", so the corpus is noise FOLLOWED BY a real chain and
    /// the verdict is compared against the offset the boundary is known to be
    /// at.
    ///
    /// An earlier version measured pure noise in a 4096-byte buffer and got
    /// 0/400 at every depth. That number was an artefact twice over: the scan
    /// was parked (see [`DirectionStream::try_resync`]), and once unparked a
    /// buffer that small refutes most candidates for free, because a 2-byte
    /// prefix off arbitrary bytes claims ~32 KiB and there is nowhere to put
    /// it. Both would have read as "the depth discriminates beautifully".
    ///
    /// A wrong boundary is also SELF-CORRECTING and visible: the chain is only
    /// `d` frames long, so the reader desynchronises again within a few frames
    /// and the accounting shows repeated recoveries. That is why a rate in the
    /// low percent is a usable answer rather than a disqualifying one.
    #[test]
    fn the_resync_scan_lands_on_the_true_boundary_across_noise() {
        // xorshift64*, so the corpus is deterministic across machines and
        // across runs — a measurement nobody can reproduce is an anecdote.
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            state.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        const TRIALS: usize = 10;
        // The real region must be LONGER THAN ONE MAXIMUM FRAME, and finding
        // that out is itself a result: a shorter one let the reader's very
        // first read swallow a plausible-but-bogus 60 KB length, jump past
        // every real frame, and stall on `NeedMoreBytes` having never
        // desynchronised at all. That is not an artefact of the fixture — it
        // is what a mid-frame attach does to a flow that then ENDS, and it is
        // recorded in this round's carry rather than papered over here.
        const REAL_FRAMES: u64 = 12_000;
        let one = |i: u64| framed(&frame_wire(i, &oam_record(i)), 2);
        let real: Vec<u8> = (0..REAL_FRAMES).flat_map(one).collect();
        assert!(
            real.len() > MAX_FRAME_PAYLOAD,
            "the fixture must outlast one bogus maximum-length frame"
        );

        // The offsets a correctly-framed reader would report, for a given
        // amount of noise in front of the real chain.
        let boundaries = |noise_len: usize| -> alloc::collections::BTreeSet<usize> {
            let mut at = noise_len;
            (0..REAL_FRAMES)
                .map(|i| {
                    let here = at;
                    at += one(i).len();
                    here
                })
                .collect()
        };

        let mut worst_at_default = usize::MAX;
        for noise_len in [512usize, 8192, 65536] {
            // ONE corpus per noise length, reused across depths: an unpaired
            // sweep made a deeper chain look WORSE than a shallower one, which
            // a depth-`d+1` chain being a depth-`d` chain forbids, and that
            // impossibility is how the flaw was spotted.
            let corpus: Vec<Vec<u8>> = (0..TRIALS)
                .map(|_| {
                    let mut buf: Vec<u8> = (0..noise_len).map(|_| (next() >> 24) as u8).collect();
                    buf.extend_from_slice(&real);
                    buf
                })
                .collect();
            let truth = boundaries(noise_len);
            for depth in [4usize, 6, 8] {
                let mut worst_recovered = usize::MAX;
                let mut total_resyncs = 0usize;
                let mut trials_without_recovery = 0usize;
                let mut wrong_after_last_resync = 0usize;
                let mut worst_lead_in = 0usize;
                for buf in &corpus {
                    // END TO END, through the real entry point: a scan that
                    // resumes on a framing which steps over the boundary is
                    // not stuck there — the next implausible header
                    // desynchronises it again, and the rescan starts closer.
                    // Judging the scan on ONE acceptance would have scored
                    // that self-correction as a permanent failure.
                    let mut s = PassiveSession::new().with_resync_depth(depth);
                    s.push(Direction::A, buf);
                    let mut recovered = 0usize;
                    let mut resyncs_here = 0usize;
                    // After the LAST recovery: how many frames the reader
                    // reports before its framing rejoins the true boundaries
                    // (`lead_in`), and how many it reports off them AFTERWARDS
                    // (`drift`). The second must be zero — a framing that
                    // rejoined the truth and then left it again is the
                    // confident-nonsense failure this round exists to remove.
                    let (mut lead_in, mut drift, mut rejoined) = (0usize, 0usize, false);
                    loop {
                        match s.next_frame(Direction::A) {
                            Ok(f) => {
                                if f.resync.is_some() {
                                    total_resyncs += 1;
                                    resyncs_here += 1;
                                    lead_in = 0;
                                    drift = 0;
                                    rejoined = false;
                                }
                                if truth.contains(&f.stream_offset) {
                                    recovered += 1;
                                    rejoined = true;
                                } else if rejoined {
                                    drift += 1;
                                } else {
                                    lead_in += 1;
                                }
                            }
                            Err(PassiveStall::Desynchronised { .. }) => {}
                            Err(PassiveStall::NeedMoreBytes) => break,
                        }
                    }
                    if resyncs_here == 0 {
                        trials_without_recovery += 1;
                    }
                    wrong_after_last_resync += drift;
                    worst_lead_in = worst_lead_in.max(lead_in);
                    worst_recovered = worst_recovered.min(recovered);
                }
                let pct = worst_recovered * 100 / truth.len();
                std::eprintln!(
                    "noise {noise_len:>5}  depth {depth:>2}: worst trial kept \
                     {worst_recovered:>5} of {} real frames ({pct}%), \
                     {total_resyncs} resyncs, {trials_without_recovery} trials \
                     never recovered, lead-in {worst_lead_in}, drift \
                     {wrong_after_last_resync}, over {TRIALS} trials",
                    truth.len()
                );
                if depth == DEFAULT_RESYNC_DEPTH {
                    worst_at_default = worst_at_default.min(pct);
                    // THE TWO CLAIMS THIS ROUND MAKES, and neither is "the
                    // first accepted boundary is always right" — at long noise
                    // runs it is not, and it does not need to be, because a
                    // wrong resume is corrected by the next desynchronisation.
                    //
                    // (1) Recovery is REACHABLE: a hole no longer ends the
                    //     direction. Today's number here is 0 of 10 trials.
                    assert_eq!(
                        trials_without_recovery, 0,
                        "noise {noise_len}: a trial never recovered its framing"
                    );
                    // (2) Recovery STICKS: once the reader has resumed for the
                    //     last time, every frame it reports sits on a real
                    //     boundary. A recovery that drifted again would be the
                    //     confident-nonsense failure this whole round exists
                    //     to remove.
                    assert_eq!(
                        wrong_after_last_resync, 0,
                        "noise {noise_len}: the framing rejoined the true \
                         boundaries and then left them again"
                    );
                    // The lead-in is the cost of resuming a frame or two early
                    // on a chain that runs INTO the boundary. Bounded, not
                    // zero, and bounded is the honest claim.
                    assert!(
                        worst_lead_in <= 8,
                        "noise {noise_len}: {worst_lead_in} frames before the \
                         framing rejoined the truth"
                    );
                }
            }
        }
        // The FRACTION kept is a weaker number and it is reported rather than
        // pinned tight, because what limits it is not the scan: the loss is
        // identical at every depth, and its cause is a read that happens
        // BEFORE any desynchronisation — a 2-byte prefix off arbitrary bytes
        // claims up to 65535, and a credible header behind it (42 of 256) is
        // enough for the reader to swallow that much real data as one frame.
        // Nothing in the framing refutes it. That is a SECOND defect, measured
        // here and carried, not fixed by resynchronisation.
        assert!(
            worst_at_default >= 30,
            "at depth {DEFAULT_RESYNC_DEPTH} the worst trial kept only \
             {worst_at_default}% of the real frames after the hole"
        );
    }

    /// Recovery OFF is a real setting, not a rhetorical one: at depth 0 the
    /// scan never runs and the direction stays abandoned however many frames
    /// arrive. The damage-probe arm for every test above.
    #[test]
    fn depth_zero_abandons_the_direction_exactly_as_before() {
        let mut s = PassiveSession::new().with_resync_depth(0);
        s.push(Direction::A, &bogus_frame(0x1F));
        assert!(s.next_frame(Direction::A).is_err());
        for i in 0..(DEFAULT_RESYNC_DEPTH as u64 * 4) {
            s.push(Direction::A, &framed(&frame_wire(i, &oam_record(i)), 2));
        }
        assert_eq!(
            s.next_frame(Direction::A).err(),
            Some(PassiveStall::NeedMoreBytes),
            "no amount of evidence revives a direction whose recovery is off"
        );
        assert_eq!(s.resync_accounting(Direction::A).recoveries, 0);
    }

    // ─── R311y609 (C12) — sequence-number loss accounting ───

    /// The plane this closes: a reader that sees frames 0, 1, 5 must be able
    /// to say THREE were lost, and say it per conduit.
    #[test]
    fn a_sequence_number_gap_counts_the_frames_the_reader_never_saw() {
        let mut s = established(vec![]);
        assert!(
            s.context().sn_mask().is_some(),
            "an InitAck was observed, so the ring is known"
        );
        for sn in [0u64, 1, 5, 6] {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        let verdicts: Vec<Option<SnVerdict>> = (0..4)
            .map(|_| s.next_frame(Direction::A).expect("frame").sn_verdict)
            .collect();
        assert_eq!(
            verdicts,
            vec![
                Some(SnVerdict::Baseline),
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Gap {
                    missing: 3,
                    hole: 1
                }),
                Some(SnVerdict::Continuous),
            ]
        );
        let acc = s.sn_accounting(Direction::A);
        assert_eq!(acc.frames, 4);
        assert_eq!(acc.missing, 3);
        assert_eq!(acc.gaps, 1);
        assert_eq!(acc.duplicates, 0);
        assert_eq!(acc.without_resolution, 0);
        // The peer direction is a separate account.
        assert_eq!(s.sn_accounting(Direction::B), SnAccounting::default());
    }

    /// A message that carries no sequence number gets no verdict — otherwise a
    /// keepalive-only stretch of a capture would read as loss.
    #[test]
    fn a_message_without_a_sequence_number_gets_no_verdict() {
        let mut s = established(vec![]);
        s.push(
            Direction::A,
            &framed(&[wz_codecs::wire_const::T_MID_KEEP_ALIVE], 2),
        );
        assert_eq!(s.next_frame(Direction::A).expect("ka").sn_verdict, None);
        assert_eq!(s.sn_accounting(Direction::A).frames, 0);
    }

    /// Without an InitAck there is no ring mask, and a gap verdict would be
    /// arbitrary: too wide reads a wraparound as a gap, too narrow the
    /// reverse. The population of unjudged frames is COUNTED, because
    /// `missing = 0` is unreadable without it.
    #[test]
    fn an_unresolved_session_reports_absence_rather_than_a_gap() {
        let mut s = PassiveSession::new();
        assert_eq!(s.context().sn_mask(), None);
        for sn in [0u64, 9] {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        for _ in 0..2 {
            assert_eq!(
                s.next_frame(Direction::A).expect("frame").sn_verdict,
                Some(SnVerdict::WithoutResolution)
            );
        }
        let acc = s.sn_accounting(Direction::A);
        assert_eq!(acc.without_resolution, 2);
        assert_eq!((acc.missing, acc.gaps), (0, 0), "absence is not zero loss");
    }

    /// An Init that STATES a resolution and a batch size (the S flag set), with
    /// a cookie of `cookie` zero bytes on an InitAck: `sn_res` is the packed
    /// byte, whose low two bits are the SN ring's width code.
    fn init_wire_stating(is_ack: bool, sn_res: u8, batch_size: u16, cookie: usize) -> Vec<u8> {
        let mut flags = wz_codecs::wire_const::FLAG_T_INIT_S;
        if is_ack {
            flags |= wz_codecs::wire_const::FLAG_T_INIT_A;
        }
        let zeros = vec![0u8; cookie];
        let body = wz_codecs::init_body::InitBody {
            version: 0x09,
            cbyte: 0x31,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xAAu8; 4] as &[u8]).unwrap(),
            s: Some(wz_codecs::init_body::InitBodyS { sn_res, batch_size }),
            cookie_len: is_ack.then_some(cookie as u64).into(),
            cookie: is_ack
                .then(|| sce_forge_runtime::codec::Bytes::try_from(&zeros[..]).unwrap())
                .into(),
        };
        let mut wire = vec![flags | wz_codecs::wire_const::T_MID_INIT];
        wire.extend_from_slice(&body.encode_to_vec());
        wire
    }

    /// A session whose Init pair stated a 7-bit ring and a batch of 100 bytes,
    /// the InitAck carrying a cookie of 120 bytes: longer than the batch, and
    /// a unit no sender of the session's batches could have written. The
    /// cookie stays under the 128 bytes an inline-storage build holds, so
    /// every feature set reads the same InitAck.
    fn stating_session() -> PassiveSession {
        let mut s = PassiveSession::new();
        s.push(
            Direction::A,
            &framed(&init_wire_stating(false, 0, 100, 0), 2),
        );
        s.push(
            Direction::B,
            &framed(&init_wire_stating(true, 0, 100, 120), 2),
        );
        s.next_frame(Direction::A).expect("init syn");
        s.next_frame(Direction::B).expect("init ack");
        s
    }

    /// The floors a session's bytes put under its parameters. An Init is sent
    /// before the batch is agreed, so the 120-byte cookie above counts for
    /// nothing, and the handshake's own values stand until a data unit shows
    /// more.
    #[test]
    fn a_handshake_unit_is_not_bound_by_the_batch_it_negotiates() {
        let s = stating_session();
        assert_eq!(s.context().batch_size(), Some(100));
        assert_eq!(s.unit_extents(Direction::B), UnitExtents::default());
        let batch = s.batch_size_floor();
        assert_eq!(
            (batch.value, batch.basis, batch.at_least),
            (Some(100), Basis::Stated, None)
        );
    }

    /// The batch of a session is the smaller of its Inits', whichever is seen first and though the
    /// InitAck states a larger one or none. Turned red by the InitAck's read alone.
    #[test]
    fn the_batch_of_a_session_is_the_smaller_of_its_inits() {
        let syn = init_wire_stating(false, 0x0a, 100, 0);
        for ack in [
            init_wire_stating(true, 0x0a, 2048, 0),
            init_wire(true, vec![]),
        ] {
            for syn_first in [true, false] {
                let mut s = PassiveSession::new();
                let mut inits = [(Direction::A, &syn), (Direction::B, &ack)];
                if !syn_first {
                    inits.reverse();
                }
                for (direction, init) in inits {
                    s.push(direction, &framed(init, 2));
                    s.next_frame(direction).expect("an init");
                }
                assert_eq!(s.context().batch_size(), Some(100), "{ack:02x?}");
            }
        }
    }

    /// A unit longer than the stated batch, and an SN past the stated ring,
    /// are the bytes contradicting the handshake: the reading is `Conflicting`
    /// with neither value taken, the floor is the unit's length and the
    /// narrowest ring that holds the SN, and the handshake's value is kept
    /// beside them.
    #[test]
    fn a_unit_beyond_the_stated_batch_and_an_sn_beyond_the_stated_ring_conflict() {
        let mut s = stating_session();
        let mut batch_of_oams = Vec::new();
        for id in 0..60 {
            batch_of_oams.extend_from_slice(&oam_record(id));
        }
        let unit = frame_wire(200, &batch_of_oams);
        assert!(unit.len() > 100, "the fixture is longer than the batch");
        s.push(Direction::A, &framed(&unit, 2));
        s.next_frame(Direction::A).expect("a data unit");
        let batch = s.batch_size_floor();
        assert_eq!(batch.basis, Basis::Conflicting);
        assert_eq!(
            (batch.value, batch.stated, batch.at_least),
            (None, Some(100), Some(unit.len() as u64))
        );
        let ring = s.sn_mask_floor();
        assert_eq!(ring.basis, Basis::Conflicting);
        assert_eq!(
            (ring.value, ring.stated, ring.at_least),
            (None, Some(0x7F), Some(0x3FFF)),
            "SN 200 does not fit 7 bits and does fit 14"
        );
    }

    /// Within what the handshake stated, the bytes agree and the reading stays
    /// `Stated`, with no floor written.
    #[test]
    fn units_within_the_stated_limits_leave_the_reading_stated() {
        let mut s = stating_session();
        s.push(Direction::A, &framed(&frame_wire(5, &oam_record(5)), 2));
        s.next_frame(Direction::A).expect("a data unit");
        assert_eq!(s.unit_extents(Direction::A).largest_sn, Some(5));
        for floor in [s.batch_size_floor(), s.sn_mask_floor()] {
            assert_eq!(floor.basis, Basis::Stated);
            assert_eq!(floor.at_least, None);
        }
    }

    /// The observer judges a peer's ring at the width the wire carries, whatever ring the build's
    /// own sessions run: the 64-bit ring (`0x03`) the Inits state is the 63-bit mask, a step
    /// past 32 bits is continuous, and the ring's seam is a wrap rather than a jump.
    #[test]
    fn a_64_bit_ring_is_judged_whatever_ring_the_build_runs() {
        let mut s = PassiveSession::new();
        s.push(
            Direction::A,
            &framed(&init_wire_stating(false, 0x03, 1_024, 0), 2),
        );
        s.push(
            Direction::B,
            &framed(&init_wire_stating(true, 0x03, 1_024, 0), 2),
        );
        s.next_frame(Direction::A).expect("init syn");
        s.next_frame(Direction::B).expect("init ack");
        let mask = u64::MAX >> 1;
        assert_eq!(s.context().sn_mask(), Some(mask));
        let far = 1u64 << 40;
        for (direction, first, second) in [(Direction::A, far, far + 1), (Direction::B, mask, 0)] {
            for sn in [first, second] {
                s.push(direction, &framed(&frame_wire(sn, &oam_record(0)), 2));
            }
            assert_eq!(
                s.next_frame(direction).expect("frame").sn_verdict,
                Some(SnVerdict::Baseline)
            );
            assert_eq!(
                s.next_frame(direction).expect("frame").sn_verdict,
                Some(SnVerdict::Continuous),
                "{first:#x} -> {second:#x}"
            );
        }
    }

    /// An SN past 32 bits on a link with no handshake puts the 64-bit ring under the session,
    /// whatever ring the build's own sessions run.
    #[test]
    fn an_sn_past_32_bits_floors_the_ring_at_64_bits() {
        let mut s = PassiveSession::new();
        s.push(
            Direction::A,
            &framed(&frame_wire(1u64 << 40, &oam_record(0)), 2),
        );
        s.next_frame(Direction::A).expect("a data unit");
        assert_eq!(s.sn_mask_floor().at_least, Some(u64::MAX >> 1));
    }

    /// With no handshake in the capture nothing is stated, and the bytes give
    /// the floors: the longest unit of either direction, and the narrowest
    /// negotiable ring that holds the largest SN, which is no floor at all
    /// while that is the narrowest of the four.
    #[test]
    fn without_a_handshake_the_bytes_give_the_floors() {
        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&frame_wire(3, &oam_record(3)), 2));
        s.next_frame(Direction::A).expect("a data unit");
        assert_eq!(s.sn_mask_floor().basis, Basis::Absent);
        assert_eq!(
            s.sn_mask_floor().at_least,
            None,
            "7 bits is every session's floor"
        );
        assert!(s.batch_size_floor().at_least.is_some_and(|n| n > 0));
        // 20000 does not fit 14 bits: the 28-bit ring is the narrowest left.
        let unit = frame_wire(20_000, &oam_record(1));
        s.push(Direction::B, &framed(&unit, 2));
        s.next_frame(Direction::B).expect("a data unit");
        assert_eq!(s.sn_mask_floor().at_least, Some(0x0FFF_FFFF));
        assert_eq!(s.sn_mask_floor().value, None);
        let longest = s
            .unit_extents(Direction::A)
            .longest_unit
            .max(unit.len() as u64);
        assert_eq!(s.batch_size_floor().at_least, Some(longest));
    }

    /// A unit that did not read whole may not be a unit, so what it carries
    /// bounds nothing.
    #[test]
    fn a_unit_that_does_not_read_whole_counts_nothing() {
        let mut s = PassiveSession::new();
        // A Frame header and no SN behind it.
        let torn = [wz_codecs::wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R];
        s.push(Direction::A, &framed(&torn, 2));
        let frame = s.next_frame(Direction::A).expect("a record, error and all");
        assert!(frame.frame.is_err(), "the fixture does not decode");
        assert_eq!(s.unit_extents(Direction::A), UnitExtents::default());
    }

    /// Without a ring there is no verdict, and the step to the next integer is
    /// still counted: 7, 8, 9 follow, 20 breaks, 21 follows, and a repeated 21
    /// breaks. The first frame is neither.
    #[test]
    fn an_unresolved_session_still_counts_steps_to_the_next_integer() {
        let mut s = PassiveSession::new();
        let sns = [7u64, 8, 9, 20, 21, 21];
        for sn in sns {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        for _ in sns {
            assert_eq!(
                s.next_frame(Direction::A).expect("frame").sn_verdict,
                Some(SnVerdict::WithoutResolution)
            );
        }
        assert_eq!(
            s.sn_steps(Direction::A),
            SnSteps {
                follows: 3,
                breaks: 2
            }
        );
        assert_eq!(s.sn_steps(Direction::B), SnSteps::default());
    }

    /// With a ring the steps are the verdicts: a continuous frame follows, and a
    /// gap, a duplicate and a reorder break.
    #[test]
    fn a_resolved_session_counts_steps_from_its_verdicts() {
        let mut s = established(vec![]);
        for sn in [4u64, 5, 5, 3, 6, 9] {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        for _ in 0..6 {
            s.next_frame(Direction::A).expect("frame");
        }
        assert_eq!(
            s.sn_steps(Direction::A),
            SnSteps {
                follows: 2,
                breaks: 3
            }
        );
    }

    /// SNs seen before the ring arrived are not a baseline for the ring: the
    /// first frame judged against it is a `Baseline`, as it was before unringed
    /// SNs were kept, and the steps before and after are both counted.
    #[test]
    fn the_ring_arriving_starts_its_verdicts_from_a_baseline() {
        let mut s = PassiveSession::new();
        for sn in [1u64, 2] {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
            s.next_frame(Direction::A).expect("unringed frame");
        }
        let mut s = establish(s, vec![]);
        for sn in [3u64, 4] {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        let verdicts: Vec<Option<SnVerdict>> = (0..2)
            .map(|_| s.next_frame(Direction::A).expect("frame").sn_verdict)
            .collect();
        assert_eq!(
            verdicts,
            vec![Some(SnVerdict::Baseline), Some(SnVerdict::Continuous)]
        );
        assert_eq!(
            s.sn_steps(Direction::A),
            SnSteps {
                follows: 2,
                breaks: 0
            }
        );
    }

    // ─── a batch header inferred where no Init pair was seen ───

    /// A `Frame` behind the uncompressed `BatchHeader` (`0x00`), the batch a
    /// compressed session sends when the batch is too small to compress.
    fn headed_frame(sn: u64) -> Vec<u8> {
        let mut wire = vec![0x00];
        wire.extend_from_slice(&frame_wire(sn, &oam_record(sn)));
        wire
    }

    /// A COMPRESSED SESSION JOINED MID-STREAM, as a real one measured
    /// (`captures/corpus/zenoh-udp-lz4-midsession.pcap`): every datagram opens
    /// with the header byte, and read as a message that byte is an OAM MID and
    /// the unit does not decode. The first unit that reads whole only behind
    /// the header makes the direction headed, and from then on its Frames
    /// decode, with their SN steps. The other direction sent nothing and is not
    /// touched.
    #[test]
    fn a_compressed_session_joined_mid_stream_infers_its_batch_header() {
        let mut s = PassiveSession::new();
        assert_eq!(s.context().batch_header(Direction::A), BatchHeader::Absent);
        let first = s.next_datagram(Direction::A, &headed_frame(40), 0);
        assert_eq!(
            s.context().batch_header(Direction::A),
            BatchHeader::Inferred
        );
        assert!(
            first.iter().all(|f| f.frame.is_ok() && f.unit_read_whole),
            "the unit that showed the header is itself read headed: {first:?}"
        );
        for (i, sn) in [41u64, 42].into_iter().enumerate() {
            let unit = s.next_datagram(Direction::A, &headed_frame(sn), i + 1);
            assert!(unit.iter().all(|f| f.unit_read_whole), "{unit:?}");
        }
        assert_eq!(
            s.sn_steps(Direction::A),
            SnSteps {
                follows: 2,
                breaks: 0
            }
        );
        assert_eq!(s.context().batch_header(Direction::B), BatchHeader::Absent);
    }

    /// A session with no header is never read as headed: a unit that reads
    /// whole as it stands is never asked what it reads as behind a header.
    #[test]
    fn a_plain_session_joined_mid_stream_infers_no_header() {
        let mut s = PassiveSession::new();
        for sn in 0..4u64 {
            s.next_datagram(Direction::A, &frame_wire(sn, &oam_record(sn)), sn as usize);
        }
        assert_eq!(s.context().batch_header(Direction::A), BatchHeader::Absent);
    }

    /// THE INFERENCE FOLLOWS THE BYTES BOTH WAYS. A headed unit makes the
    /// direction headed, and a plain unit after it that reads whole only as it
    /// stands makes it plain again: noise ahead of a stream's first true
    /// boundary can read whole behind a header once, and a reading that stuck
    /// would refuse every real unit behind it.
    #[test]
    fn an_inferred_header_gives_way_to_a_unit_that_reads_whole_without_one() {
        let mut s = PassiveSession::new();
        s.next_datagram(Direction::A, &headed_frame(1), 0);
        assert_eq!(
            s.context().batch_header(Direction::A),
            BatchHeader::Inferred
        );
        let plain = s.next_datagram(Direction::A, &frame_wire(2, &oam_record(2)), 1);
        assert_eq!(s.context().batch_header(Direction::A), BatchHeader::Absent);
        assert!(plain.iter().all(|f| f.unit_read_whole), "{plain:?}");
    }

    /// Where the Init pair WAS seen, the negotiation is the answer and the
    /// bytes are not asked: a session that did not negotiate compression reads
    /// a header byte as the message it is not, as its peer would.
    #[test]
    fn a_negotiated_session_is_not_read_headed_by_inference() {
        let mut s = established(vec![]);
        let unit = s.next_datagram(Direction::A, &headed_frame(7), 0);
        assert_eq!(s.context().batch_header(Direction::A), BatchHeader::Absent);
        assert!(!unit.iter().all(|f| f.unit_read_whole), "{unit:?}");
    }

    /// The same on a stream, joined at a unit boundary. A stream's boundary is
    /// judged by its first byte before the unit is read, and with nothing
    /// negotiated that byte is expected to be a message header: the header
    /// byte desynchronises the direction once, and the scan finds the framing
    /// again on a chain of boundaries that all open with a header byte, which
    /// makes the direction headed. Every unit from the resumed offset on reads
    /// whole, with its SN steps.
    #[test]
    fn a_compressed_stream_joined_mid_stream_infers_its_batch_header() {
        let mut s = PassiveSession::new();
        let units = 2 * DEFAULT_RESYNC_DEPTH as u64;
        for sn in 10..10 + units {
            s.push(Direction::B, &framed(&headed_frame(sn), 2));
        }
        let mut read = 0u64;
        loop {
            match s.next_frame(Direction::B) {
                Ok(frame) => {
                    assert!(frame.frame.is_ok() && frame.unit_read_whole, "{frame:?}");
                    read += 1;
                }
                Err(PassiveStall::Desynchronised { .. }) => {}
                Err(PassiveStall::NeedMoreBytes) => break,
            }
        }
        assert_eq!(read, units, "the scan resumed at the first boundary");
        assert_eq!(s.resync_accounting(Direction::B).recoveries, 1);
        assert_eq!(
            s.context().batch_header(Direction::B),
            BatchHeader::Inferred
        );
        assert_eq!(s.sn_steps(Direction::B).follows, units - 1);
        // The grounds: the one framing found again on headed boundaries, and
        // every unit read from it, each whole only behind its header.
        assert_eq!(
            s.batch_header_evidence(Direction::B),
            BatchHeaderEvidence {
                headed_units: units,
                plain_units: 0,
                headed_resyncs: 1,
                plain_resyncs: 0,
            }
        );
    }

    /// HOW A STREAM DIRECTION'S FRAMING WAS FIRST JUDGED. A direction that
    /// frames a unit first held its framing, and keeps that answer through a
    /// later loss; one that loses it first lost it, and keeps that answer
    /// through the recovery (the headed stream above); a hole the source
    /// reported judges nothing, and the unit framed after it decides.
    #[test]
    fn a_stream_directions_framing_is_judged_by_what_happened_first() {
        let mut s = PassiveSession::new();
        assert_eq!(s.first_framing(Direction::A), None);
        s.push(Direction::A, &framed(&frame_wire(1, &oam_record(1)), 2));
        s.next_frame(Direction::A).expect("a unit");
        assert_eq!(s.first_framing(Direction::A), Some(true));
        s.note_gap(Direction::A, 7);
        assert_eq!(s.first_framing(Direction::A), Some(true), "a later loss");

        let mut joined = PassiveSession::new();
        for sn in 10..10 + 2 * DEFAULT_RESYNC_DEPTH as u64 {
            joined.push(Direction::B, &framed(&headed_frame(sn), 2));
        }
        while !matches!(
            joined.next_frame(Direction::B),
            Err(PassiveStall::NeedMoreBytes)
        ) {}
        assert_eq!(joined.resync_accounting(Direction::B).recoveries, 1);
        assert_eq!(
            joined.first_framing(Direction::B),
            Some(false),
            "lost, then found"
        );

        let mut gapped = PassiveSession::new();
        gapped.note_gap(Direction::A, 0);
        assert_eq!(gapped.first_framing(Direction::A), None, "a reported hole");
        assert_eq!(gapped.first_framing(Direction::B), None);
    }

    /// THE FRONTS OF AN UNBROKEN CHAIN. Each unit's first byte past its prefix
    /// is handed out once, a unit waiting for its body included; the front
    /// that ends the chain is handed out too; and after the first loss no
    /// front is, the reported hole included.
    #[test]
    fn a_chain_hands_out_each_front_once_until_it_breaks() {
        let wire = frame_wire(1, &oam_record(1));
        let unit = framed(&wire, 2);
        let mut s = PassiveSession::new();
        s.push(Direction::A, &unit[..3]);
        assert!(matches!(
            s.next_frame(Direction::A),
            Err(PassiveStall::NeedMoreBytes)
        ));
        let first = StreamFront {
            offset: 2,
            byte: wire[0],
        };
        assert_eq!(s.take_chain_front(Direction::A), Some(first));
        s.push(Direction::A, &unit[3..]);
        s.next_frame(Direction::A).expect("the unit");
        assert_eq!(s.take_chain_front(Direction::A), None, "judged once");
        s.push(Direction::A, &unit);
        s.next_frame(Direction::A).expect("the second unit");
        let second = s.take_chain_front(Direction::A).expect("a front");
        assert_eq!(second.offset, unit.len() + 2);
        // A prefix whose front is no transport ID ends the chain, and is
        // handed out.
        s.push(Direction::A, &[4, 0, 0x0B, 0, 0, 0]);
        assert!(matches!(
            s.next_frame(Direction::A),
            Err(PassiveStall::Desynchronised { .. })
        ));
        assert_eq!(
            s.take_chain_front(Direction::A),
            Some(StreamFront {
                offset: 2 * unit.len() + 2,
                byte: 0x0B
            })
        );
        s.push(Direction::A, &unit);
        while s.next_frame(Direction::A).is_ok() {}
        assert_eq!(s.take_chain_front(Direction::A), None, "past the loss");

        let mut gapped = PassiveSession::new();
        gapped.note_gap(Direction::B, 5);
        gapped.push(Direction::B, &unit);
        while gapped.next_frame(Direction::B).is_ok() {}
        assert_eq!(gapped.take_chain_front(Direction::B), None);
    }

    /// THE COMPRESSION READING AND ITS GROUNDS, where no Init was seen. A
    /// direction whose units read whole only behind a header says the session
    /// negotiated compression, and its count of such units is what that rests
    /// on. When the other direction's units then read whole with no header,
    /// the two directions disagree: the reading has grounds and they conflict,
    /// which is not the same answer as having none.
    #[test]
    fn compression_is_read_from_the_bytes_with_its_grounds_where_no_init_was_seen() {
        let mut s = PassiveSession::new();
        assert_eq!(
            s.compression_reading(),
            Reading {
                value: None,
                basis: Basis::Absent
            }
        );
        for (i, sn) in [1u64, 2, 3].into_iter().enumerate() {
            s.next_datagram(Direction::A, &headed_frame(sn), i);
        }
        assert_eq!(
            s.compression_reading(),
            Reading {
                value: Some(true),
                basis: Basis::Inferred
            }
        );
        assert_eq!(
            s.batch_header_evidence(Direction::A),
            BatchHeaderEvidence {
                headed_units: 3,
                ..BatchHeaderEvidence::default()
            }
        );
        assert!(s.batch_header_evidence(Direction::B).is_empty());
        s.next_datagram(Direction::B, &frame_wire(9, &oam_record(9)), 3);
        assert_eq!(s.batch_header_evidence(Direction::B).plain_units, 1);
        assert_eq!(
            s.compression_reading(),
            Reading {
                value: None,
                basis: Basis::Conflicting
            }
        );
    }

    /// Where the Init pair was seen the handshake states compression, and the
    /// bytes after the first Init are not asked. The unit that carried the
    /// InitSyn was read while no Init had been seen, and counts as what it
    /// was, one unit that reads whole with no header; nothing after it counts.
    #[test]
    fn a_negotiated_session_states_its_compression_and_counts_no_evidence_after_an_init() {
        let mut s = established(vec![]);
        s.next_datagram(Direction::A, &headed_frame(7), 0);
        assert_eq!(
            s.compression_reading(),
            Reading {
                value: Some(false),
                basis: Basis::Stated
            }
        );
        assert_eq!(
            s.batch_header_evidence(Direction::A),
            BatchHeaderEvidence {
                plain_units: 1,
                ..BatchHeaderEvidence::default()
            }
        );
        assert!(s.batch_header_evidence(Direction::B).is_empty());
    }

    /// A capture that begins INSIDE a headed unit: the stream loses its framing
    /// on the tail it cannot frame, finds it again on boundaries that open with
    /// the header byte, and reads the units behind them headed.
    #[test]
    fn a_compressed_stream_joined_inside_a_unit_resynchronises_on_headed_boundaries() {
        let mut s = PassiveSession::new();
        let mut wire = framed(&headed_frame(20), 2);
        wire.drain(..3);
        for sn in 21..21 + 2 * DEFAULT_RESYNC_DEPTH as u64 {
            wire.extend_from_slice(&framed(&headed_frame(sn), 2));
        }
        s.push(Direction::A, &wire);
        let mut read = 0;
        loop {
            match s.next_frame(Direction::A) {
                Ok(frame) => {
                    assert!(frame.unit_read_whole, "{frame:?}");
                    read += 1;
                }
                Err(PassiveStall::Desynchronised { .. }) => {}
                Err(PassiveStall::NeedMoreBytes) => break,
            }
        }
        assert!(read > 0, "the framing was found again");
        assert_eq!(s.resync_accounting(Direction::A).recoveries, 1);
        assert_eq!(
            s.context().batch_header(Direction::A),
            BatchHeader::Inferred
        );
    }

    /// A duplicate and a reorder are NOT loss, and neither may move the
    /// baseline — the rule `RxSn::admit` applies on the participant side. A
    /// tracker that let a stale SN rewind the counter would fabricate a gap
    /// out of the next in-order frame.
    #[test]
    fn a_duplicate_and_a_reorder_are_not_counted_as_loss() {
        let mut s = established(vec![]);
        for sn in [4u64, 5, 5, 3, 6] {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        let verdicts: Vec<Option<SnVerdict>> = (0..5)
            .map(|_| s.next_frame(Direction::A).expect("frame").sn_verdict)
            .collect();
        assert_eq!(
            verdicts,
            vec![
                Some(SnVerdict::Baseline),
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Duplicate),
                Some(SnVerdict::OutOfWindow),
                // 6 follows 5, NOT 3: the stale SNs did not move the baseline.
                Some(SnVerdict::Continuous),
            ]
        );
        let acc = s.sn_accounting(Direction::A);
        assert_eq!((acc.missing, acc.gaps), (0, 0));
        assert_eq!((acc.duplicates, acc.out_of_window), (1, 1));
    }

    /// Read every frame of `sns` on direction A of an established session, in
    /// order, and return the session and the verdicts.
    fn sn_verdicts(sns: &[u64]) -> (PassiveSession, Vec<Option<SnVerdict>>) {
        let mut s = established(vec![]);
        for &sn in sns {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        let verdicts = sns
            .iter()
            .map(|_| s.next_frame(Direction::A).expect("frame").sn_verdict)
            .collect();
        (s, verdicts)
    }

    /// The parts of `missing` add up to it.
    fn assert_missing_is_split(acc: SnAccounting) {
        assert_eq!(
            acc.missing,
            acc.reordered + acc.unfilled + acc.pending + acc.untracked,
            "{acc:?}"
        );
    }

    /// A frame that arrives late into the hole a gap left is REORDERED, not
    /// stale: it names the gap's hole and what the hole still lacks, a second
    /// copy of a filled SN and an SN behind the hole are out of the window,
    /// and none of them moves the baseline.
    #[test]
    fn a_late_frame_into_a_gaps_hole_is_reordered_and_names_the_hole() {
        let (s, verdicts) = sn_verdicts(&[0, 1, 4, 3, 2, 2, 0, 5]);
        assert_eq!(
            verdicts,
            vec![
                Some(SnVerdict::Baseline),
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Gap {
                    missing: 2,
                    hole: 1
                }),
                Some(SnVerdict::Reordered {
                    hole: 1,
                    sn: 3,
                    remaining: 1
                }),
                Some(SnVerdict::Reordered {
                    hole: 1,
                    sn: 2,
                    remaining: 0
                }),
                Some(SnVerdict::OutOfWindow),
                Some(SnVerdict::OutOfWindow),
                // 5 follows 4: the late frames did not move the baseline.
                Some(SnVerdict::Continuous),
            ]
        );
        let acc = s.sn_accounting(Direction::A);
        assert_eq!((acc.missing, acc.gaps, acc.reordered), (2, 1, 2));
        assert_eq!((acc.duplicates, acc.out_of_window), (0, 2));
        assert_eq!((acc.unfilled, acc.pending, acc.untracked), (0, 0, 0));
        assert_missing_is_split(acc);
        assert_eq!(
            s.sn_steps(Direction::A),
            SnSteps {
                follows: 2,
                breaks: 5
            }
        );
    }

    /// A hole across the ring's seam is filled from both sides of it.
    #[test]
    fn a_hole_across_the_ring_seam_is_filled_from_both_sides() {
        let mask = established(vec![]).context().sn_mask().expect("negotiated");
        let (s, verdicts) = sn_verdicts(&[mask - 1, 1, 0, mask, 2]);
        assert_eq!(
            verdicts,
            vec![
                Some(SnVerdict::Baseline),
                Some(SnVerdict::Gap {
                    missing: 2,
                    hole: 1
                }),
                Some(SnVerdict::Reordered {
                    hole: 1,
                    sn: 0,
                    remaining: 1
                }),
                Some(SnVerdict::Reordered {
                    hole: 1,
                    sn: mask,
                    remaining: 0
                }),
                Some(SnVerdict::Continuous),
            ],
            "on the ring of {mask}"
        );
        assert_missing_is_split(s.sn_accounting(Direction::A));
    }

    /// What a hole still lacks is pending while the flow goes on, and unfilled
    /// once it is over.
    #[test]
    fn a_hole_still_open_when_the_flow_ends_stays_unfilled() {
        let (s, verdicts) = sn_verdicts(&[0, 3, 1]);
        assert_eq!(
            verdicts.last(),
            Some(&Some(SnVerdict::Reordered {
                hole: 1,
                sn: 1,
                remaining: 1
            }))
        );
        let acc = s.sn_accounting(Direction::A);
        assert_eq!((acc.missing, acc.reordered, acc.pending), (2, 1, 1));
        assert_missing_is_split(acc);
        let ended = acc.ended();
        assert_eq!((ended.unfilled, ended.pending), (1, 0));
        assert_missing_is_split(ended);
    }

    /// Past the bound on open holes the oldest leaves tracking: it is counted
    /// as untracked, a late frame into it is out of the window, and a later
    /// hole is still filled.
    #[test]
    fn past_the_bound_the_oldest_hole_is_untracked() {
        let holes = sn_holes::SN_HOLE_RUNS as u64 + 1;
        let mut sns: Vec<u64> = (0..=holes).map(|n| n * 2).collect();
        sns.extend([1, holes * 2 - 1]);
        let (s, verdicts) = sn_verdicts(&sns);
        assert_eq!(
            verdicts.get(verdicts.len() - 2..),
            Some(
                &[
                    Some(SnVerdict::OutOfWindow),
                    Some(SnVerdict::Reordered {
                        hole: holes,
                        sn: holes * 2 - 1,
                        remaining: 0
                    }),
                ][..]
            )
        );
        let acc = s.sn_accounting(Direction::A);
        assert_eq!((acc.missing, acc.gaps), (holes, holes));
        assert_eq!((acc.untracked, acc.reordered), (1, 1));
        assert_eq!(acc.pending, holes - 2);
        assert_missing_is_split(acc);
    }

    /// The conduit split, which is the whole reason the tracker is not one
    /// counter per direction: zenoh mints a separate SN series per
    /// `(Priority, Reliability)`, so a reliable 0,1 interleaved with a
    /// best-effort 0,1 is FOUR continuous frames, not a gap and a rewind.
    #[test]
    fn conduits_are_judged_separately_rather_than_as_one_series() {
        let best_effort = |sn: u64| {
            let mut wire = vec![wz_codecs::wire_const::T_MID_FRAME];
            crate::vle::encode_vle_u64_into(&mut wire, sn);
            wire.extend_from_slice(&oam_record(sn));
            wire
        };
        let mut s = established(vec![]);
        s.push(Direction::A, &framed(&frame_wire(0, &oam_record(0)), 2));
        s.push(Direction::A, &framed(&best_effort(0), 2));
        s.push(Direction::A, &framed(&frame_wire(1, &oam_record(1)), 2));
        s.push(Direction::A, &framed(&best_effort(1), 2));
        let verdicts: Vec<Option<SnVerdict>> = (0..4)
            .map(|_| s.next_frame(Direction::A).expect("frame").sn_verdict)
            .collect();
        assert_eq!(
            verdicts,
            vec![
                Some(SnVerdict::Baseline),
                Some(SnVerdict::Baseline),
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Continuous),
            ],
            "the reliable and best-effort series do not see each other"
        );
        assert_eq!(s.sn_accounting(Direction::A).missing, 0);
    }

    /// The ring seam: a wraparound is CONTINUOUS, not a gap of nearly the
    /// whole ring. The modular arithmetic is `crate::sn`'s and this asserts
    /// the tracker uses it rather than a plain subtraction.
    #[test]
    fn a_wraparound_is_continuous_rather_than_a_gap() {
        let mut s = established(vec![]);
        let mask = s.context().sn_mask().expect("negotiated");
        for sn in [mask, 0] {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(0)), 2));
        }
        assert_eq!(
            s.next_frame(Direction::A).expect("frame").sn_verdict,
            Some(SnVerdict::Baseline)
        );
        assert_eq!(
            s.next_frame(Direction::A).expect("frame").sn_verdict,
            Some(SnVerdict::Continuous),
            "SN 0 follows SN {mask} on a ring of {mask}"
        );
        assert_eq!(s.sn_accounting(Direction::A).missing, 0);
    }

    /// The two loss numbers answer DIFFERENT questions and a capture with a
    /// hole shows both: `skipped` is what this reader could not parse,
    /// `missing` is what the sender numbered and nobody saw. Reporting one as
    /// the other is how a dissector blames the wire for its own gap.
    #[test]
    fn skipped_bytes_and_missing_frames_are_different_numbers() {
        let mut s = established(vec![]);
        s.push(Direction::A, &framed(&frame_wire(0, &oam_record(0)), 2));
        s.next_frame(Direction::A).expect("baseline");
        // A hole in the capture: the bytes of frames 1..=3 never arrive, and
        // what does arrive is misframed rubbish followed by frame 4 onward.
        let bogus = bogus_frame(0x1F);
        s.push(Direction::A, &bogus);
        assert!(s.next_frame(Direction::A).is_err(), "desynchronises");
        for sn in 4..(4 + DEFAULT_RESYNC_DEPTH as u64) {
            s.push(Direction::A, &framed(&frame_wire(sn, &oam_record(sn)), 2));
        }
        let f = s.next_frame(Direction::A).expect("resumes");
        assert_eq!(f.resync.expect("recovered").skipped, bogus.len());
        assert_eq!(
            f.sn_verdict,
            Some(SnVerdict::Gap {
                missing: 3,
                hole: 1
            }),
            "the wire numbered three frames this reader never saw"
        );
        assert_eq!(s.sn_accounting(Direction::A).missing, 3);
        assert_eq!(
            s.resync_accounting(Direction::A).skipped_bytes,
            bogus.len() as u64
        );
    }

    /// R311y631 (§1.2b) — THE CONSUMED LENGTH IS ASSERTED BY LANDING ON A
    /// SENTINEL, never by writing a number down.
    ///
    /// Every case is one real message, built by the production encoders, with a
    /// one-byte KeepAlive appended. If `parse_inbound_consuming` reports a
    /// length that is even one byte off, the walk starts the next decode inside
    /// or past the sentinel and the second message is not a KeepAlive — so the
    /// assertion is on the DECODER's own arithmetic and not on this test
    /// author's idea of each body's layout. That distinction is the whole
    /// reason the number is trustworthy: a hand-written expected length would
    /// agree with a hand-written encoder and prove nothing about the wire.
    #[test]
    #[cfg(feature = "codec-keep-alive")]
    fn every_measurable_message_reports_the_length_that_lands_on_the_next_one() {
        let sentinel = crate::wire_const::T_MID_KEEP_ALIVE;
        let mut cases: Vec<(&str, Vec<u8>)> = vec![
            ("InitSyn", init_wire(false, Vec::new())),
            ("InitAck", init_wire(true, Vec::new())),
            (
                "InitSyn with an extension chain",
                init_wire(false, vec![unit_ext(est_ext::COMPRESSION)]),
            ),
            ("OpenSyn", open_wire(false)),
            ("OpenAck", open_wire(true)),
            ("KeepAlive", vec![sentinel]),
            ("Close", {
                let mut w = vec![wz_codecs::wire_const::T_MID_CLOSE];
                w.extend_from_slice(&wz_codecs::close::Close { reason: 0 }.encode_to_vec());
                w
            }),
        ];
        cases.push(("KeepAlive with the Z bit and one extension", {
            let mut w = vec![sentinel | wz_codecs::wire_const::FLAG_T_Z];
            w.extend_from_slice(&crate::ext_chain::encode_ext_chain(&[unit_ext(
                est_ext::COMPRESSION,
            )]));
            w
        }));

        for (name, message) in cases {
            let mut unit = message.clone();
            unit.push(sentinel);

            let (_, consumed) =
                crate::inbound::parse_inbound_consuming(&unit).unwrap_or_else(|e| {
                    panic!(
                        "{name}: the fixture must decode before its length means anything: {e:?}"
                    )
                });
            assert_eq!(
                consumed,
                message.len(),
                "{name}: the decoder claims to have eaten {consumed} of the \
                 {} bytes its own encoder wrote",
                message.len()
            );

            let mut s = PassiveSession::new();
            let frames = s.next_datagram(Direction::A, &unit, 0);
            assert_eq!(
                frames.len(),
                2,
                "{name}: the walk must reach the sentinel behind it, got {:?}",
                frames.iter().map(|f| &f.frame).collect::<Vec<_>>()
            );
            assert!(
                matches!(frames[1].frame, Ok(InboundFrame::KeepAlive { .. })),
                "{name}: the walk landed somewhere other than the sentinel: {:?}",
                frames[1].frame
            );
            assert_eq!(
                s.unaccounted_batch_bytes(Direction::A),
                0,
                "{name}: every byte of the unit was attributed"
            );
            assert_eq!(frames[0].batch_index, 0, "{name}");
            assert_eq!(frames[1].batch_index, 1, "{name}");
        }
    }

    /// Transport OAM (MID 0x00), MEASURED BY LANDING ON THE SENTINEL — the
    /// same discipline as the sweep above, and the reason this MID needed an
    /// arm in `parse_inbound` at all.
    ///
    /// As `Unknown { mid: 0x00 }` it consumed ZERO bytes, so a batch carrying
    /// one reported everything behind it as unaccounted for and the walk
    /// stopped: the analyzer lost the rest of the unit to a message it merely
    /// could not name. That is R311y605's JOIN defect one MID over, and the
    /// assertion that separates the two states is `frames.len()`, not the
    /// naming.
    ///
    /// The fixture is hand-built from UPSTREAM's writer (`zenoh-codec/src/
    /// transport/oam.rs` writes header, `id:z16`, extensions, payload — the
    /// chain BEFORE the body, which no other transport MID does), because wz
    /// has no OAM encoder to build it from. The ext entry is the mandatory
    /// `qos` upstream declares for this carrier, so the admissibility leg is
    /// judged rather than `Unjudged`.
    #[test]
    #[cfg(feature = "codec-keep-alive")]
    fn a_transport_oam_is_measured_so_the_batch_walk_reaches_what_follows_it() {
        let sentinel = crate::wire_const::T_MID_KEEP_ALIVE;
        let body = [0xDEu8, 0xAD, 0xBE, 0xEF];

        let mut oam = alloc::vec![wz_codecs::wire_const::T_MID_OAM | 0x40 | 0x80];
        crate::vle::encode_vle_u64_into(&mut oam, 300); // id:z16
        oam.push(0x01 | 0x10 | 0x20); // ext qos: id 1, MANDATORY, z64, chain end
        crate::vle::encode_vle_u64_into(&mut oam, 7);
        crate::vle::encode_vle_u64_into(&mut oam, body.len() as u64);
        oam.extend_from_slice(&body);
        let oam_len = oam.len();

        let mut unit = oam.clone();
        unit.push(sentinel);

        let (frame, consumed) =
            crate::inbound::parse_inbound_consuming(&unit).expect("the OAM decodes");
        assert_eq!(
            consumed, oam_len,
            "the decoder claims to have eaten {consumed} of the {oam_len} \
             bytes upstream's writer would have written"
        );
        match &frame {
            InboundFrame::Oam {
                id,
                encoding,
                body: decoded,
                extensions,
                ..
            } => {
                assert_eq!(*id, 300);
                assert_eq!(*encoding, 2, "ENC_ZBUF");
                assert_eq!(decoded.as_slice(), &body);
                assert_eq!(extensions.len(), 1);
            }
            other => panic!("not an Oam: {other:?}"),
        }
        // The chain is JUDGED, not merely carried: `qos` is the one mandatory
        // extension this carrier declares, so a reader can say the message is
        // admissible instead of reporting a reach limit.
        assert_eq!(
            frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
            crate::ext_admit::ExtAdmission::Admissible
        );

        let mut s = PassiveSession::new();
        let frames = s.next_datagram(Direction::A, &unit, 0);
        assert_eq!(
            frames.len(),
            2,
            "the walk must reach the sentinel behind the OAM, got {:?}",
            frames.iter().map(|f| &f.frame).collect::<Vec<_>>()
        );
        assert!(matches!(
            frames[1].frame,
            Ok(InboundFrame::KeepAlive { .. })
        ));
        assert_eq!(s.unaccounted_batch_bytes(Direction::A), 0);

        // The RESERVED encoding (0b11) is refused rather than measured, which
        // is upstream's own answer (`_ => return Err(DidntRead)`). A length
        // reported for it would step the walk onto bytes whose meaning the
        // spec declines to define.
        let reserved = alloc::vec![wz_codecs::wire_const::T_MID_OAM | 0x60, 0x01, sentinel];
        assert!(matches!(
            crate::inbound::parse_inbound_consuming(&reserved),
            Err(crate::parse_error::InboundParseError::ReservedEncoding)
        ));
    }

    /// The SAME halt, one field in: an OAM whose `id` zint is wider than the
    /// `u16` it decodes into.
    ///
    /// R311y878 gave `T_MID_OAM` an arm so a batch could walk past it, and
    /// read the id with the REFUSING `vle_u16`. Upstream does not refuse:
    /// `OamId = u16` (`zenoh-protocol/src/transport/oam.rs:16`) is read on the
    /// plain `Zenoh080`, whose derive is `let x: u64 = self.read(reader)?;
    /// Ok(x as u16)` (`zenoh-codec/src/core/zint.rs`, `uint_impl!(u16)`). So a
    /// unit stock zenoh reads to the end still stopped this walk dead, and
    /// every message batched behind the OAM was lost again — the arm had moved
    /// the halt from the MID to one of its fields rather than removing it.
    ///
    /// Measured the way the arm itself was: by LANDING ON THE SENTINEL. The
    /// discriminator is `frames.len()`, not the id.
    #[test]
    #[cfg(feature = "codec-keep-alive")]
    fn an_oam_id_wider_than_u16_must_not_stop_the_batch_walk_either() {
        let sentinel = crate::wire_const::T_MID_KEEP_ALIVE;
        let body = [0xDEu8, 0xAD, 0xBE, 0xEF];
        // 0x1_0002 needs three VLE bytes and truncates to 2 — a value a
        // conforming peer reaches, and a width `vle_u16` refuses.
        let wide = 0x1_0002u64;

        let mut oam = alloc::vec![wz_codecs::wire_const::T_MID_OAM | 0x40];
        crate::vle::encode_vle_u64_into(&mut oam, wide);
        crate::vle::encode_vle_u64_into(&mut oam, body.len() as u64);
        oam.extend_from_slice(&body);
        let oam_len = oam.len();

        let mut unit = oam.clone();
        unit.push(sentinel);

        let (frame, consumed) =
            crate::inbound::parse_inbound_consuming(&unit).expect("upstream decodes this OAM");
        assert_eq!(
            consumed, oam_len,
            "the decoder must eat the whole message, wide id included"
        );
        match &frame {
            InboundFrame::Oam { id, .. } => assert_eq!(
                *id, 2,
                "the decoder reported an id the receiving peer never computes"
            ),
            other => panic!("not an Oam: {other:?}"),
        }

        let mut s = PassiveSession::new();
        let frames = s.next_datagram(Direction::A, &unit, 0);
        assert_eq!(
            frames.len(),
            2,
            "the walk must reach the sentinel behind the OAM, got {:?}",
            frames.iter().map(|f| &f.frame).collect::<Vec<_>>()
        );
        assert!(matches!(
            frames[1].frame,
            Ok(InboundFrame::KeepAlive { .. })
        ));
        assert_eq!(s.unaccounted_batch_bytes(Direction::A), 0);
    }

    /// The counter-case of the sentinel behind an OAM above, as the wire has it: a
    /// KeepAlive behind a `Frame`'s last record is a message of its own, as upstream's
    /// pipeline writes one into the open batch and its reader reads it. Upstream's
    /// `Frame` reader stops at the first message that does not decode as a network
    /// one and rewinds, and the batch's loop reads that message next
    /// (`commons/zenoh-codec/src/transport/frame.rs` @ `reader.rewind(mark);`,
    /// `io/zenoh-transport/src/unicast/universal/rx.rs` @ `while !batch.is_empty() {`).
    ///
    /// The decode of the unit still hands the `Frame` the tail of the unit, since
    /// only the walk of its records says where they end; the walk cuts it there.
    #[test]
    #[cfg(feature = "codec-keep-alive")]
    fn a_keepalive_behind_a_frame_is_a_message_of_its_own() {
        let records = oam_record(1);
        let mut unit = frame_wire(3, &records);
        let frame_len = unit.len();
        unit.push(crate::wire_const::T_MID_KEEP_ALIVE);

        let (_, consumed) =
            crate::inbound::parse_inbound_consuming(&unit).expect("the frame decodes");
        assert_eq!(
            consumed,
            frame_len + 1,
            "the decode of the unit hands the Frame the tail of the unit"
        );

        let mut s = PassiveSession::new();
        let frames = s.next_datagram(Direction::A, &unit, 0);
        assert_eq!(
            frames.len(),
            2,
            "the Frame and the KeepAlive behind it, got {:?}",
            frames.iter().map(|f| &f.frame).collect::<Vec<_>>()
        );
        match &frames[0].frame {
            Ok(InboundFrame::Frame { payload, .. }) => {
                assert_eq!(
                    payload.as_slice(),
                    records.as_slice(),
                    "the Frame's records"
                )
            }
            other => panic!("expected the Frame, got {other:?}"),
        }
        let Carried::Batch(batch) = &frames[0].carried else {
            panic!("the Frame carried no batch")
        };
        assert!(batch.is_complete());
        assert_eq!(batch.next_message_at, Some(records.len()));
        assert!(matches!(
            frames[1].frame,
            Ok(InboundFrame::KeepAlive { .. })
        ));
        assert_eq!(frames[1].unit_offset, frame_len);
        assert_eq!(s.unaccounted_batch_bytes(Direction::A), 0);
    }

    /// R311y631 (§1.2b) — THE STREAM HALF, which R311y626's pin never reached.
    ///
    /// A length prefix delimits a BATCH exactly as a datagram boundary does —
    /// zenoh runs the same `while !batch.is_empty()` loop on its unicast stream
    /// path (`zenoh-transport-1.5.0/src/unicast/universal/rx.rs:220`) — so the
    /// message behind a KeepAlive inside one envelope was being dropped here
    /// too. `next_frame` keeps its one-message-per-call shape, which is what
    /// lets every existing caller's `while let Ok(..)` loop pick up the second
    /// message without being rewritten.
    #[test]
    #[cfg(feature = "codec-keep-alive")]
    fn a_stream_envelope_holding_two_messages_yields_both() {
        let mut body = vec![crate::wire_const::T_MID_KEEP_ALIVE];
        body.extend_from_slice(&frame_wire(7, &oam_record(9)));

        let mut s = PassiveSession::new();
        s.push(Direction::A, &framed(&body, PREFIX_WIDTH_UNIVERSAL));

        let first = s.next_frame(Direction::A).expect("the KeepAlive in front");
        let second = s.next_frame(Direction::A).expect("the Frame behind it");
        assert!(
            matches!(first.frame, Ok(InboundFrame::KeepAlive { .. })),
            "{:?}",
            first.frame
        );
        match &second.frame {
            Ok(InboundFrame::Frame { sn, .. }) => assert_eq!(*sn, 7, "the Frame's own sn"),
            other => panic!("the second message of the envelope is a Frame: {other:?}"),
        }
        assert_eq!(
            first.stream_offset, second.stream_offset,
            "ONE envelope, so one anchor -- which is why the batch index exists"
        );
        assert_eq!(first.batch_index, 0);
        assert_eq!(second.batch_index, 1);
        assert_eq!(
            first.prefix_width, PREFIX_WIDTH_UNIVERSAL,
            "the prefix framed the whole unit, so it is every message's width"
        );
        assert_eq!(second.prefix_width, PREFIX_WIDTH_UNIVERSAL);
        assert!(
            matches!(s.next_frame(Direction::A), Err(PassiveStall::NeedMoreBytes)),
            "and the envelope is then exhausted rather than replayed"
        );
        assert_eq!(s.unaccounted_batch_bytes(Direction::A), 0);
    }

    /// R311y631 (§1.2b) — a tail the walk cannot MEASURE is counted, and is not
    /// reported as a message.
    ///
    /// `0x08` is no MID zenoh defines (the space is `0x00..=0x07`), so nothing
    /// can say where that candidate ends. Emitting a record for it would place
    /// a message at an offset this reader guessed; the bytes are counted
    /// instead. That is the difference between this round and the silence
    /// §1.2b named: the loss now has a number, and the number is in the
    /// direction it arrived on.
    ///
    /// The fixture was `0x00` until transport OAM gained a decode arm, and the
    /// premise written beside it — "no MID zenoh defines" — was FALSE the
    /// whole time: `0x00` is `id::OAM`. It passed because this reader could
    /// not name it, which is the fixture agreeing with the defect rather than
    /// with the wire.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn a_batch_tail_that_cannot_be_measured_is_counted_rather_than_silent() {
        let mut unit = vec![crate::wire_const::T_MID_KEEP_ALIVE];
        unit.extend_from_slice(&[0x08, 0x11, 0x22]);

        let mut s = PassiveSession::new();
        let frames = s.next_datagram(Direction::A, &unit, 0);
        assert_eq!(
            frames.len(),
            1,
            "the KeepAlive is reported and the unmeasurable tail is NOT: {:?}",
            frames.iter().map(|f| &f.frame).collect::<Vec<_>>()
        );
        assert_eq!(
            s.unaccounted_batch_bytes(Direction::A),
            3,
            "three bytes the walk could not attribute to any message"
        );
        assert_eq!(
            s.unaccounted_batch_bytes(Direction::B),
            0,
            "and they are charged to the direction they arrived on"
        );
    }

    /// R311y631 (§1.2b) — at the FRONT of a unit the same byte still reports
    /// itself, because there the offset is not in question.
    ///
    /// The asymmetry is deliberate and is the whole of the rule: past the front
    /// the walk only stands where the previous message SAID the next one began,
    /// and a record read from a guessed offset is manufactured. At offset zero
    /// the caller handed these bytes over as one unit, so an undecodable
    /// datagram still says what it could not read instead of vanishing.
    ///
    /// `0x08` for the reason given on the sibling above: the `0x00` this used
    /// to use is `id::OAM`, and a fixture that needs an UNNAMEABLE MID must
    /// pick one outside the space rather than one this reader had not yet
    /// learned.
    #[test]
    fn an_unmeasurable_message_at_the_front_of_a_unit_still_reports_itself() {
        let mut s = PassiveSession::new();
        let frames = s.next_datagram(Direction::A, &[0x08, 0x11], 0);
        assert_eq!(frames.len(), 1);
        assert!(
            matches!(frames[0].frame, Ok(InboundFrame::Unknown { mid: 8 })),
            "{:?}",
            frames[0].frame
        );
        assert_eq!(
            s.unaccounted_batch_bytes(Direction::A),
            2,
            "and the whole unit is unaccounted for, because its extent is what \
             is unknown"
        );
    }
}

/// A multicast group's SNs, judged on the ring and from the start each
/// sender's JOIN states ([`FlowContext::joined_caps`],
/// [`PassiveSession::start_sns_at_join`]).
///
/// The JOINs are the codec's bytes, and every frame carries a real OAM record,
/// so a reading that disagrees with the encoders fails here. The capture of
/// stock zenohd that holds the same rule on upstream's own bytes is
/// `wz-capture`'s.
#[cfg(all(test, feature = "codec-join"))]
mod join_ring_tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;
    use wz_codecs::wire_const;

    const MULTICAST: LinkHandshake = LinkHandshake::Absent;

    /// A JOIN from the peer `zid`, its next SNs `next` (reliable, best effort),
    /// with the S flag and `sn_res` when `sn_res` is given, and with the QoS
    /// extension stating `qos` when that is given.
    fn join(zid: u8, sn_res: Option<u8>, next: (u64, u64), qos: Option<&[(u64, u64)]>) -> Vec<u8> {
        let zid = [zid; 4];
        let body = wz_codecs::join::Join {
            version: wire_const::PROTOCOL_VERSION,
            // whatami peer (0x01), a 4-byte zid.
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&zid[..]).unwrap(),
            s: sn_res.map(|sn_res| wz_codecs::join::JoinS {
                sn_res,
                batch_size: 2048,
            }),
            lease: 10_000,
            next_sn_reliable: next.0,
            next_sn_best_effort: next.1,
        };
        let mut flags = 0;
        if sn_res.is_some() {
            flags |= wire_const::FLAG_T_JOIN_S;
        }
        if qos.is_some() {
            flags |= wire_const::FLAG_T_Z;
        }
        let mut wire = vec![wire_const::T_MID_JOIN | flags];
        wire.extend_from_slice(&body.encode_to_vec());
        if let Some(pairs) = qos {
            let mut ext_body = Vec::new();
            for (reliable, best_effort) in pairs {
                crate::vle::encode_vle_u64_into(&mut ext_body, *reliable);
                crate::vle::encode_vle_u64_into(&mut ext_body, *best_effort);
            }
            wire.push(crate::join_decode::JOIN_QOS_EXT_EID);
            crate::vle::encode_vle_u64_into(&mut wire, ext_body.len() as u64);
            wire.extend_from_slice(&ext_body);
        }
        wire
    }

    /// A reliable FRAME at `sn` on `priority`, carrying one OAM record. The
    /// priority rides the frame's QoS extension (id `0x1`, mandatory, z64)
    /// unless it is the default, which a sender without QoS never writes.
    fn frame(sn: u64, priority: crate::qos::Priority) -> Vec<u8> {
        let mut header = wire_const::T_MID_FRAME | wire_const::FLAG_T_FRAME_R;
        let qos = priority != crate::qos::Priority::DEFAULT;
        if qos {
            header |= wire_const::FLAG_T_Z;
        }
        let mut wire = vec![header];
        crate::vle::encode_vle_u64_into(&mut wire, sn);
        if qos {
            wire.push(crate::ext_header::ext_identity(
                0x1,
                true,
                crate::ext_header::EXT_ENC_Z64,
            ));
            crate::vle::encode_vle_u64_into(&mut wire, u64::from(priority.wire_byte()));
        }
        wire.extend_from_slice(
            &wz_codecs::lent::Oam {
                id: sn,
                ..Default::default()
            }
            .encode_to_vec(),
        );
        wire
    }

    fn data(sn: u64) -> Vec<u8> {
        frame(sn, crate::qos::Priority::DEFAULT)
    }

    /// Read `units` as datagrams of `direction` on a multicast group, and
    /// return the SN verdict of every message, in order.
    fn read(
        s: &mut PassiveSession,
        direction: Direction,
        units: &[Vec<u8>],
    ) -> Vec<Option<SnVerdict>> {
        units
            .iter()
            .enumerate()
            .flat_map(|(i, unit)| s.next_datagram_on(direction, unit, i, MULTICAST))
            .map(|f| {
                assert!(f.frame.is_ok(), "every fixture decodes: {:?}", f.frame);
                assert!(!f.inadmissible_on_link, "{:?}", f.frame);
                f.sn_verdict
            })
            .collect()
    }

    /// The claim as it was filed: a JOIN with its S flag clear states the
    /// default ring and where the sender's SNs are, so the frame lost after it
    /// is counted, and only the frame before it is without a ring.
    #[test]
    fn a_join_starts_its_senders_sns_and_the_frame_lost_after_it_is_counted() {
        let mut s = PassiveSession::new();
        let got = read(
            &mut s,
            Direction::A,
            &[
                data(3),
                join(0xA1, None, (10, 0), None),
                data(10),
                data(11),
                data(13),
            ],
        );
        assert_eq!(
            got,
            vec![
                Some(SnVerdict::WithoutResolution),
                None,
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Gap {
                    missing: 1,
                    hole: 1
                }),
            ]
        );
        let acc = s.sn_accounting(Direction::A);
        assert_eq!((acc.missing, acc.gaps, acc.without_resolution), (1, 1, 1));
        assert_eq!(
            s.context().sn_mask(),
            Some(crate::sn::wire::mask_from_res(2))
        );
        assert_eq!(
            s.context().batch_size(),
            Some(crate::peer_init_caps::DEFAULT_MULTICAST_BATCH_SIZE),
            "an S-clear JOIN states the multicast default, not the unicast one"
        );
    }

    /// The JOIN's `next_sn` is the baseline, not the first frame after it: a
    /// frame lost right after the JOIN is a gap, as upstream's receiver, which
    /// syncs to `next_sn`, would drop the frame before the one it accepts.
    #[test]
    fn the_first_frame_after_a_join_is_judged_against_its_next_sn() {
        let mut s = PassiveSession::new();
        let got = read(
            &mut s,
            Direction::A,
            &[join(0xA1, None, (10, 0), None), data(12)],
        );
        assert_eq!(
            got,
            vec![
                None,
                Some(SnVerdict::Gap {
                    missing: 2,
                    hole: 1
                })
            ]
        );
        assert_eq!(s.sn_accounting(Direction::A).without_resolution, 0);
    }

    /// The ring is the one the JOIN states, and only that tells this apart
    /// from a default: on the 7-bit ring of an S-set JOIN with `sn_res` 0, SN
    /// 1 after 127 is a gap of one across the wrap, where the default ring
    /// would read it as far behind.
    #[test]
    fn an_s_set_join_states_a_narrow_ring_and_a_gap_across_its_wrap_is_counted() {
        let mut s = PassiveSession::new();
        let got = read(
            &mut s,
            Direction::A,
            &[
                join(0xA1, Some(0x00), (126, 0), None),
                data(126),
                data(127),
                data(1),
            ],
        );
        assert_eq!(
            got,
            vec![
                None,
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Gap {
                    missing: 1,
                    hole: 1
                }),
            ]
        );
        assert_eq!(s.context().sn_mask(), Some(127));
        assert_eq!(s.context().batch_size(), Some(2048));
        assert_eq!(s.sn_accounting(Direction::A).missing, 1);
    }

    /// A later JOIN of the same sender moves nothing, so what was lost before
    /// it is counted by the next frame; a JOIN that names another sender
    /// starts the SNs again, at its own `next_sn`.
    #[test]
    fn a_later_join_of_the_same_sender_moves_nothing_and_another_sender_restarts() {
        let mut s = PassiveSession::new();
        let got = read(
            &mut s,
            Direction::A,
            &[
                join(0xA1, None, (10, 0), None),
                data(10),
                data(11),
                // 12 and 13 were sent and lost; the periodic JOIN says 14.
                join(0xA1, None, (14, 0), None),
                data(14),
                // Another zid on the same socket: a new sender.
                join(0xB2, None, (500, 0), None),
                data(500),
            ],
        );
        assert_eq!(
            got,
            vec![
                None,
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Continuous),
                None,
                Some(SnVerdict::Gap {
                    missing: 2,
                    hole: 1
                }),
                None,
                Some(SnVerdict::Continuous),
            ]
        );
        let acc = s.sn_accounting(Direction::A);
        assert_eq!(acc.missing, 2);
        // The new sender's SNs start again, so the first sender's hole can
        // no longer be filled.
        assert_eq!((acc.unfilled, acc.pending), (2, 0));
    }

    /// With the QoS extension each priority starts at its own pair, and the
    /// body's `next_sn` is not read.
    #[test]
    fn a_qos_join_starts_every_priority_at_its_own_pair() {
        use crate::qos::Priority;
        let pairs: Vec<(u64, u64)> = (0..Priority::NUM as u64)
            .map(|p| (100 + p, 200 + p))
            .collect();
        let mut s = PassiveSession::new();
        let got = read(
            &mut s,
            Direction::A,
            &[
                // The body's pair is upstream's decoy under QoS
                // (`(PrioritySn::DEFAULT, Some(Box::new(tmp)))`).
                join(0xA1, None, (0, 0), Some(&pairs)),
                frame(102, Priority::from_wire(2)),
                frame(107, Priority::DEFAULT),
            ],
        );
        assert_eq!(
            got,
            vec![
                None,
                Some(SnVerdict::Continuous),
                // DEFAULT is priority 5, which starts at 105.
                Some(SnVerdict::Gap {
                    missing: 2,
                    hole: 1
                }),
            ]
        );
    }

    /// A JOIN on a link with a handshake is refused by every participant there,
    /// so it states no ring and the InitAck's stays the only one.
    #[test]
    fn a_join_on_a_link_with_a_handshake_is_inadmissible_and_states_nothing() {
        let mut s = PassiveSession::new();
        let frames = s.next_datagram(Direction::A, &join(0xA1, None, (10, 0), None), 0);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].inadmissible_on_link);
        assert_eq!(s.context().joined_caps, [None; 2]);
        assert_eq!(s.context().sn_mask(), None);
        let frames = s.next_datagram(Direction::A, &data(10), 1);
        assert_eq!(frames[0].sn_verdict, Some(SnVerdict::WithoutResolution));
    }

    /// Two senders on one flow each have their own ring; the flow states none
    /// when they disagree, and each direction's frames are judged on its own.
    #[test]
    fn two_senders_on_one_flow_are_judged_each_on_the_ring_its_join_states() {
        let mut s = PassiveSession::new();
        read(
            &mut s,
            Direction::A,
            &[join(0xA1, Some(0x00), (126, 0), None)],
        );
        read(&mut s, Direction::B, &[join(0xB2, None, (126, 0), None)]);
        assert_eq!(
            s.context().sn_mask(),
            None,
            "the senders state different rings"
        );
        assert_eq!(s.context().sn_mask_of(Direction::A), Some(127));
        assert_eq!(
            s.context().sn_mask_of(Direction::B),
            Some(crate::sn::wire::mask_from_res(2))
        );
        assert_eq!(
            read(&mut s, Direction::A, &[data(127), data(1)]),
            vec![
                Some(SnVerdict::Gap {
                    missing: 1,
                    hole: 1
                }),
                Some(SnVerdict::Gap {
                    missing: 1,
                    hole: 2
                })
            ]
        );
        assert_eq!(
            read(&mut s, Direction::B, &[data(126), data(128)]),
            vec![
                Some(SnVerdict::Continuous),
                Some(SnVerdict::Gap {
                    missing: 1,
                    hole: 1
                })
            ],
            "128 is on B's ring, which is wider than 7 bits"
        );
    }
}
