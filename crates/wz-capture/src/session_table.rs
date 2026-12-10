// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The capture read as SESSIONS: one row per zenoh session, with the cells a
//! sessions editor shows and nothing a consumer has to join or interpret.
//!
//! # The unit, and why it is not the flow
//!
//! Every other plane here is keyed by a FLOW, the unit the wire hands out. A
//! session is the unit a person asks about: a node reconnecting from a new source
//! port is two flows and one session, a node reached over two links is two flows
//! and one session. The identity of a session is the PAIR of zids its handshake
//! named, as `node::SessionGrouping` argues from upstream (a pair of zids holds at
//! most one unicast session), so a row groups the flows whose pair is the same.
//! A flow whose pair is not known is a row of its own, because grouping by a
//! guess is the failure this plane exists to avoid.
//!
//! # A tap has no local side
//!
//! The ROLE a passive observer can state is the OBSERVED INITIATOR: the zid of the
//! end that sent the InitSyn. The other end is the acceptor, the zid of the end
//! that sent the InitAck. Neither is "local" and neither is "remote": there is no
//! such thing at a tap, and a column that said so would be an invention.
//!
//! # Counters are kept at INGEST
//!
//! The decoded messages a dissection holds are capped by `frames_per_flow`, and a
//! live tap trims them from the front. A row built from them would lose the
//! handshake of a long session (the Init is the oldest message), report a count
//! that stops growing at the ceiling, and date a session from the oldest message
//! it still held. So what a row needs is taken where the data arrives, in a
//! [`LinkIngest`] on each flow, and from two counters the dissection already keeps
//! at ingest and that no trim moves:
//!
//! * `frames` is the count of messages EVER produced for the flow's lists
//!   ([`crate::messages::MessageList::produced`]);
//! * `bytes` is the flow's recovered byte count (`ByteResidue::recovered`), taken
//!   at the point the flow's bytes are recovered, before anything reads them;
//! * a TCP flow's `stream_anomalies` are its two assemblers' counters
//!   ([`crate::tcp::StreamAssembler::anomalies`]), counted as segments arrive
//!   and the fields the dissection's health sums.
//!
//! # What a cell that cannot be stated looks like
//!
//! A value this reader cannot state is an explicit `null`, never an omitted key,
//! and the `unstated` list of the row or flow object it sits in carries one
//! entry for it naming the cell and a
//! REASON WORD: a consumer shows an unknown as "not read" and must not have to
//! test for a key to learn that. The reasons are the closed set [`Unstated`],
//! declared beside the document and held to this walk by a test, and which of
//! them a cell can carry is [`Cell::reasons`], held by a test to every row.
//!
//! # Flows that are not sessions
//!
//! A multicast group has no handshake and no pair: a peer announces itself to the
//! listeners with a Join, and the node plane records that as an END of a flow,
//! never as a link. A row would invent a pair, so such a flow is not a row. It is
//! COUNTED under [`Excluded`], and so is a flow that carried only discovery
//! (Scout, Hello). The test for "no handshake" is the dissector's own, taken
//! where it is made ([`LinkIngest::handshake_absent`]).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use wz_session_core::inbound::InboundFrame;
use wz_session_core::parse_error::InboundParseError;
use wz_session_core::passive::{
    Direction, PassiveFrame, ReadingEvidence, SessionPhase, SnSteps, UnitReading, VersionEvidence,
};
use wz_session_core::scouting_message::ScoutingFrame;

use crate::link::{FlowKey, Integrity, LinkKind};
use crate::tcp::StreamAnomalies;
use crate::tls::KeySource;
use crate::zenoh_evidence::{Observation, ZenohEvidence};
use crate::{Dissection, FlowDissection, Framing};

/// What the ingest path keeps about one flow that no retention bound may take
/// away.
///
/// Three facts, each one a statement about what ARRIVED rather than about what is
/// still held: the capture instants of the first and the last packet, the zids of
/// the two Inits (which is the identity of a session and is on the OLDEST message
/// of a flow, the first one a ceiling discards), and whether the link was seen to
/// have no handshake.
#[derive(Debug, Clone, Default)]
pub struct LinkIngest {
    /// The smallest capture instant of a packet of this flow, nanoseconds.
    first_ns: Option<u64>,
    /// The largest.
    last_ns: Option<u64>,
    /// Per direction (`A` is index 0), the zid in the latest Init that
    /// direction sent and whether that Init was an InitAck.
    named: [Option<(Vec<u8>, bool)>; 2],
    /// Some datagram of this flow arrived on a link that has no handshake.
    handshake_absent: bool,
    /// The flow produced at least one message this reader decoded as a zenoh
    /// transport message of a kind it knows. An `Unknown` MID is a message the
    /// reader produced and did not understand, and is not evidence that the
    /// bytes are zenoh: four junk bytes decode to one.
    understood: bool,
    /// What the flow's version-bearing messages said, counted here for the
    /// reason the module gives: an Init is the oldest message of a flow and the
    /// first a retention ceiling discards. See [`VersionEvidence`].
    versions: VersionEvidence,
    /// Whether those messages, where they announced another version, form an
    /// exchange that makes the flow zenoh of that version; counted here for the
    /// same reason. See [`crate::foreign_zenoh`].
    foreign: crate::foreign_zenoh::ForeignZenoh,
    /// The ICMP and ICMPv6 errors that quoted a packet of this flow, bounded.
    /// See [`crate::control`].
    control_errors: crate::control::FlowErrors,
    /// What the flow's IP headers and frames said, per direction. See
    /// [`crate::ip_facts`].
    ip_facts: crate::ip_facts::FlowFacts,
    /// What a TCP flow's connection did: windows, acknowledgements,
    /// retransmissions, attempts. Empty for every other flow. See
    /// [`crate::tcp_facts`].
    tcp_facts: crate::tcp_facts::TcpFacts,
    /// How the flow's framing units read, counted at ingest for the same reason
    /// [`Self::versions`] is. See [`ReadingEvidence`].
    readings: ReadingEvidence,
    /// The observations of the zenoh test, in the order they arrived: the cookie
    /// echoes, the version headers, the unit readings and the Init roles as this
    /// path reads them, and the SN steps and the framing judgements as the flow's
    /// sessions count them ([`Self::settle`]).
    observed: ZenohEvidence,
    /// Per direction, the cookie of the latest InitAck that direction sent, for
    /// the OpenSyn of the other direction to be compared with. Only a flow that
    /// carried an InitAck holds one.
    init_ack_cookie: [Option<Vec<u8>>; 2],
    /// The capture-global index of the packet being read, which every
    /// observation is made at.
    packet: u64,
    /// What the flow's sessions had counted when they were last settled.
    settled: SessionObservations,
    /// The Init roles were observed: once, when both directions' Inits are
    /// first held.
    roles_observed: bool,
    /// The observations made at [`Self::packet`] and not yet settled.
    outbox: Vec<Observation>,
    /// The pair the flow names now, in zid order, and the packet it began to.
    named_pair: Option<(PairKey, u64)>,
    /// The number the row's evidence knows this flow's link by.
    row_link: Option<u64>,
    /// Per stream direction (`A` then `B`): `None` until the first front of its
    /// chain is handed over, then whether that front was weighed and foreign,
    /// which settles the direction's framing ([`Self::weighs_framing`]).
    framing_settled_by_front: [Option<bool>; 2],
}

/// Two zids, in order: the key of a session row.
pub type PairKey = (Vec<u8>, Vec<u8>);

/// What one flow's settled packet gives the row of the pair it names: the
/// observations made at that packet, when the flow named the pair before it
/// (`docs/flow-zenoh-verdict.md` §6.8, D7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Forward {
    /// The row's key.
    pub pair: PairKey,
    /// The packet the observations were made at.
    pub packet: u64,
    /// The observations, in order.
    pub observations: Vec<Observation>,
}

/// Whether a flow is zenoh, as the sequential test of [`crate::zenoh_evidence`]
/// read its evidence's two sums at their FIRST crossing, where the word latches
/// (model 3). The closed set:
///
/// * `yes` -- at the first crossing the `yes` sum was at or above
///   [`crate::zenoh_evidence::model::YES_AT`] and the `no` sum above
///   [`crate::zenoh_evidence::model::NO_AT`];
/// * `no` -- at the first crossing the `no` sum was at or below the second and
///   the `yes` sum below the first;
/// * `undecided` -- otherwise: no sum has crossed, which is the word a lone
///   header earns and the word a flow starts with, or both crossed at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZenohVerdict {
    /// The evidence crossed the threshold for zenoh.
    Yes,
    /// It crossed the threshold against.
    No,
    /// It crossed neither.
    Undecided,
}

impl ZenohVerdict {
    /// The word `evidence` comes to.
    pub fn of(evidence: &ZenohEvidence) -> ZenohVerdict {
        match evidence.crossing() {
            Some(c) if c.yes && !c.no => ZenohVerdict::Yes,
            Some(c) if c.no && !c.yes => ZenohVerdict::No,
            _ => ZenohVerdict::Undecided,
        }
    }

    /// The word this verdict is written as.
    pub const fn name(self) -> &'static str {
        match self {
            ZenohVerdict::Yes => "yes",
            ZenohVerdict::No => "no",
            ZenohVerdict::Undecided => "undecided",
        }
    }

    /// Every verdict, from an exhaustive match.
    pub fn all() -> [ZenohVerdict; 3] {
        let one = |v: ZenohVerdict| match v {
            ZenohVerdict::Yes => ZenohVerdict::Yes,
            ZenohVerdict::No => ZenohVerdict::No,
            ZenohVerdict::Undecided => ZenohVerdict::Undecided,
        };
        [
            one(ZenohVerdict::Yes),
            one(ZenohVerdict::No),
            one(ZenohVerdict::Undecided),
        ]
    }

    /// Every word, sorted.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|v| v.name()).collect();
        words.sort_unstable();
        words
    }
}

/// What a flow's version-bearing messages (Init, Join, Scout, Hello) announced:
/// a different question from [`ZenohVerdict`], which asks whether the bytes are
/// zenoh as this reader reads it. The closed set:
///
/// * `none` -- no version-bearing message was read;
/// * `own` -- every one announced the version this reader reads;
/// * `foreign` -- every one announced another version;
/// * `mixed` -- both were read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnouncedVersion {
    /// No version-bearing message.
    None,
    /// This reader's version only.
    Own,
    /// Another version only.
    Foreign,
    /// Both.
    Mixed,
}

impl AnnouncedVersion {
    /// The word `evidence` comes to.
    pub fn of(evidence: VersionEvidence) -> AnnouncedVersion {
        match (evidence.own_version > 0, evidence.foreign_version > 0) {
            (false, false) => AnnouncedVersion::None,
            (true, false) => AnnouncedVersion::Own,
            (false, true) => AnnouncedVersion::Foreign,
            (true, true) => AnnouncedVersion::Mixed,
        }
    }

    /// The word this answer is written as.
    pub const fn name(self) -> &'static str {
        match self {
            AnnouncedVersion::None => "none",
            AnnouncedVersion::Own => "own",
            AnnouncedVersion::Foreign => "foreign",
            AnnouncedVersion::Mixed => "mixed",
        }
    }

    /// Every answer, from an exhaustive match.
    pub fn all() -> [AnnouncedVersion; 4] {
        let one = |v: AnnouncedVersion| match v {
            AnnouncedVersion::None => AnnouncedVersion::None,
            AnnouncedVersion::Own => AnnouncedVersion::Own,
            AnnouncedVersion::Foreign => AnnouncedVersion::Foreign,
            AnnouncedVersion::Mixed => AnnouncedVersion::Mixed,
        };
        [
            one(AnnouncedVersion::None),
            one(AnnouncedVersion::Own),
            one(AnnouncedVersion::Foreign),
            one(AnnouncedVersion::Mixed),
        ]
    }

    /// Every word, sorted.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|v| v.name()).collect();
        words.sort_unstable();
        words
    }
}

/// What a flow's Inits say about who initiated it.
///
/// Three answers, because a passive observer can be in three situations: the
/// Inits settle it, they are not there to settle it, or they contradict each
/// other (two InitSyns and no InitAck, which a conforming peer never sends and a
/// hand-built capture can).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Roles {
    /// At most one Init names each role, and the capture holds what it holds:
    /// `initiator` is the zid of the end that sent the InitSyn, `acceptor` the
    /// zid of the end that sent the InitAck, either of them absent.
    Settled {
        /// The InitSyn's sender, where the capture holds the InitSyn.
        initiator: Option<Vec<u8>>,
        /// The InitAck's sender, where the capture holds the InitAck.
        acceptor: Option<Vec<u8>>,
    },
    /// Both directions sent an InitSyn, or both an InitAck: the Inits name two
    /// nodes and do not say which one dialled.
    Contradicted,
}

impl LinkIngest {
    /// A packet of the flow arrived at `ts_ns`.
    ///
    /// The minimum and the maximum rather than the first and the last seen: a
    /// capture written by several interfaces is not in time order, and a session
    /// does not start later because its first packet was written later. A
    /// packet with no clock changes nothing, and a flow whose packets none had one
    /// reports no instant.
    pub(crate) fn observe_packet(&mut self, ts_ns: Option<u64>) {
        let Some(ns) = ts_ns else {
            return;
        };
        self.first_ns = Some(self.first_ns.map_or(ns, |held| held.min(ns)));
        self.last_ns = Some(self.last_ns.map_or(ns, |held| held.max(ns)));
    }

    /// The packet at `packet` (capture-global) is about to be read: every
    /// observation until the next is made at it. The previous packet's must
    /// have been settled ([`Self::settle`]).
    pub(crate) fn begin_packet(&mut self, packet: u64) {
        self.packet = packet;
    }

    /// One observation, made at the packet being read.
    fn record(&mut self, observation: Observation) {
        self.observed.observe(observation, self.packet);
        // Kept for the row only where there is one to hand it to.
        if self.named_pair.is_some() {
            self.outbox.push(observation);
        }
    }

    /// What the flow's sessions counted since they were last settled, as
    /// observations: the SN steps, and each stream direction whose framing was
    /// judged. A count that fell (a session the flow no longer holds) gives
    /// nothing.
    fn session_observations_since(&self, now: SessionObservations) -> Vec<Observation> {
        let was = self.settled;
        let mut out = Vec::new();
        let follows = now.steps.follows.saturating_sub(was.steps.follows);
        let breaks = now.steps.breaks.saturating_sub(was.steps.breaks);
        if follows > 0 || breaks > 0 {
            out.push(Observation::SnSteps {
                link: 0,
                follows,
                breaks,
            });
        }
        for (held, n) in [
            (true, now.framing_held.saturating_sub(was.framing_held)),
            (false, now.framing_lost.saturating_sub(was.framing_lost)),
        ] {
            for _ in 0..n {
                out.push(Observation::StreamFraming { held });
            }
        }
        out
    }

    /// What settling the packet being read would give the row of the pair the
    /// flow names, without settling it: `None` when the flow names no pair, or
    /// began to name it at this very packet (whose observations chose the pair
    /// and are not evidence about it).
    pub(crate) fn pending(&self, sessions: SessionObservations) -> Option<Forward> {
        let (pair, since) = self.named_pair.as_ref()?;
        if *since >= self.packet {
            return None;
        }
        let mut observations = self.outbox.clone();
        observations.extend(self.session_observations_since(sessions));
        Some(Forward {
            pair: pair.clone(),
            packet: self.packet,
            observations,
        })
    }

    /// The packet being read is done: what the flow's sessions counted in it
    /// is observed, and what the row of its pair takes of it is handed back.
    pub(crate) fn settle(&mut self, sessions: SessionObservations) -> Option<Forward> {
        let forward = self.pending(sessions);
        for observation in self.session_observations_since(sessions) {
            self.observed.observe(observation, self.packet);
        }
        self.settled = sessions;
        // Released, not cleared: a pass that read a whole flow at once (a
        // decryption) must not leave its burst held.
        self.outbox = Vec::new();
        forward
    }

    /// The number the row's evidence knows this flow's link by, given by
    /// `next` the first time it is asked for.
    pub(crate) fn row_link(&mut self, next: impl FnOnce() -> u64) -> u64 {
        *self.row_link.get_or_insert_with(next)
    }

    /// The number the row's evidence knows this flow's link by, if it has one.
    pub(crate) fn row_link_given(&self) -> Option<u64> {
        self.row_link
    }

    /// A datagram of the flow arrived on a link with no handshake (a multicast
    /// group, or pico's raweth).
    pub(crate) fn observe_handshake_absent(&mut self) {
        self.handshake_absent = true;
    }

    /// One message the flow's session produced.
    ///
    /// The rule is the node plane's, so a row and a node agree about who named
    /// themselves: a message the link cannot carry (`inadmissible_on_link`)
    /// names nobody, and an Init whose zid decoded to nothing names nobody. The
    /// LATEST Init of a kind wins, as it does for a link there: a flow reused by
    /// another node names the new one, and remembering the node that has gone is
    /// the failure.
    fn observe_frame(&mut self, frame: &PassiveFrame, integrity: Option<Integrity>) {
        if matches!(&frame.frame, Ok(decoded) if !matches!(decoded, InboundFrame::Unknown { .. })) {
            self.understood = true;
        }
        // Before the admissibility test: an Init on a link that cannot carry one
        // names nobody, and is still a message of a version.
        let announced = frame.frame.as_ref().map(InboundFrame::announced_version);
        self.versions.observe(announced, frame.unit_read_whole);
        // A message of another version is never read whole as a unit (the walk
        // refuses it), so it is weighed by what it carries; a Close counts only
        // out of a unit read whole, on a link that can carry one.
        if let Some(foreign) = &frame.foreign_version {
            self.foreign.observe(foreign, frame.direction, self.packet);
        }
        if matches!(&frame.frame, Ok(InboundFrame::Close { .. }))
            && frame.unit_read_whole
            && !frame.inadmissible_on_link
        {
            self.foreign.observe_close(frame.direction, self.packet);
        }
        // An Init in a unit not read whole names nobody either: see
        // `PassiveFrame::unit_read_whole`. Neither is evidence of the test: a
        // zenoh peer never sends an Init on a link without a handshake.
        if frame.inadmissible_on_link || !frame.unit_read_whole {
            return;
        }
        if let Ok(Some(version)) = announced {
            self.observe_version(version, integrity);
        }
        let seat = usize::from(frame.direction == Direction::B);
        match &frame.frame {
            Ok(InboundFrame::Init { is_ack, body, .. }) => {
                if *is_ack {
                    self.init_ack_cookie[seat] = body.cookie.as_option().map(|c| c.to_vec());
                }
                if !body.zid.is_empty() {
                    self.named[seat] = Some((body.zid.to_vec(), *is_ack));
                    self.observe_naming();
                }
            }
            Ok(InboundFrame::Open {
                is_ack: false,
                body,
                ..
            }) => self.observe_cookie_echo(seat, body.cookie.as_option().map(|c| &c[..])),
            _ => {}
        }
    }

    /// An OpenSyn from `seat`'s direction carried `cookie`: compared with the
    /// cookie the other direction's latest InitAck issued, where the capture
    /// holds one. An empty cookie on both sides matches nothing worth weighing
    /// and is not an observation.
    fn observe_cookie_echo(&mut self, seat: usize, cookie: Option<&[u8]>) {
        let Some(issued) = self.init_ack_cookie[1 - seat].as_deref() else {
            return;
        };
        let echoed = cookie.unwrap_or(&[]);
        if issued.is_empty() && echoed.is_empty() {
            return;
        }
        let matched = (issued == echoed).then_some(issued.len());
        self.record(Observation::CookieEcho { matched });
    }

    /// An Init named a direction's node: the Init roles are observed the first
    /// time both directions are named, and the pair the flow names is noted
    /// with the packet it began to.
    fn observe_naming(&mut self) {
        if let (false, Some((_, a)), Some((_, b))) =
            (self.roles_observed, &self.named[0], &self.named[1])
        {
            let opposite = a != b;
            self.roles_observed = true;
            self.record(Observation::InitRoles { opposite });
        }
        let pair = self.pair().map(|[a, b]| {
            if a <= b {
                (a.to_vec(), b.to_vec())
            } else {
                (b.to_vec(), a.to_vec())
            }
        });
        let named = self.named_pair.as_ref().map(|(p, _)| p);
        if pair.as_ref() != named {
            self.named_pair = pair.map(|p| (p, self.packet));
        }
    }

    /// The version an admissible version-bearing message announced, out of a
    /// unit read whole: this reader's confirms the check and any other
    /// violates it. Both are weighed, because an observation that could only
    /// confirm would raise the `yes` sum's expectation under the null.
    ///
    /// `integrity` is how far the unit's bytes are known to be their sender's:
    /// a sender of this wire writes its version there, so another one is an
    /// alteration on the way, of chance at most what the integrity allows
    /// (model 5). Bytes known to be altered (`None`) are not weighed.
    fn observe_version(&mut self, version: u8, integrity: Option<Integrity>) {
        let Some(integrity) = integrity else {
            return;
        };
        let own = version == wz_codecs::wire_const::PROTOCOL_VERSION;
        self.record(Observation::VersionHeader { own, integrity });
    }

    /// One framing unit's reading, as evidence of the test.
    fn observe_reading(&mut self, reading: UnitReading) {
        self.record(Observation::UnitReading(reading));
    }

    /// One framing unit the session produced: every message of it, and the unit
    /// itself counted by how it read.
    ///
    /// `frames` are the records of ONE unit, as
    /// [`wz_session_core::passive::ReadUnit`] hands them out. The messages and
    /// the unit are told together because the unit's class is stamped on its
    /// messages: a caller that told only the messages would lose the count.
    ///
    /// For a unit whose bytes no checksum the reader holds vouches for (a
    /// QUIC or WebSocket payload, a serial frame): the weaker integrity, which
    /// holds whatever happened to them.
    pub(crate) fn observe_unit(&mut self, frames: &[PassiveFrame]) {
        self.observe_unit_weighed(frames, true, Some(Integrity::Unchecked));
    }

    /// [`Self::observe_unit`] for a unit whose bytes the caller can vouch for:
    /// `integrity` is the weakest of the packets that carried them, `None`
    /// when one of them failed its checksum.
    ///
    /// `weigh_reading` is `false` for the unit of a delimited batch whose front
    /// was weighed foreign first ([`Self::observe_batch_front`]), because such a
    /// unit cannot read but `undecoded` and the front already said so. Its
    /// reading is still counted.
    pub(crate) fn observe_unit_weighed(
        &mut self,
        frames: &[PassiveFrame],
        weigh_reading: bool,
        integrity: Option<Integrity>,
    ) {
        for frame in frames {
            self.observe_frame(frame, integrity);
        }
        self.readings.observe_frames(frames);
        // An lz4 batch a build without lz4 cannot open reads `undecoded`
        // whatever its bytes are: counted as a reading, and not weighed as
        // evidence, because it says what the build can do.
        let unopenable = !wz_session_core::passive::OPENS_LZ4_BATCHES
            && frames.iter().any(|f| {
                matches!(
                    f.carried,
                    wz_session_core::passive::Carried::Undecompressible
                )
            });
        if let Some(reading) =
            UnitReading::of_frames(frames).filter(|_| weigh_reading && !unopenable)
        {
            self.observe_reading(reading);
        }
    }

    /// The first byte of a batch the link delimits (a UDP or raweth datagram,
    /// a WebSocket message), as evidence of the test
    /// ([`crate::zenoh_evidence::Check::WireFront`]), weighed before the unit
    /// read out of it. Answers whether that unit's reading is to be weighed:
    /// not when the front was foreign.
    ///
    /// A zenoh sender writes a batch at the delimited unit's first byte, and
    /// what it may write there is [`wz_codecs::wire_const::is_wire_front`]: a
    /// transport message's header, a batch header, or on a lowlatency link a
    /// network message's header. `integrity` is what the checksums of the
    /// packets that carried the byte said ([`crate::link::Checksums::integrity`]);
    /// bytes whose checksum failed (`None`) are not weighed: they are known to
    /// be altered.
    pub(crate) fn observe_batch_front(
        &mut self,
        payload: &[u8],
        integrity: Option<Integrity>,
    ) -> bool {
        let (Some(&first), Some(integrity)) = (payload.first(), integrity) else {
            return true;
        };
        let own = wz_codecs::wire_const::is_wire_front(first);
        self.record(Observation::WireFront { own, integrity });
        own
    }

    /// The front of a stream unit on a chain unbroken since the direction's
    /// first byte, where the capture holds the stream's start
    /// ([`wz_session_core::passive::PassiveSession::take_chain_front`]): the
    /// first byte past a length prefix, where a zenoh sender writes a batch's
    /// first byte as it does at a datagram's. `integrity` is that byte's
    /// packet's, `None` when its checksum failed, and then it is not weighed.
    ///
    /// The first front of a direction's chain is the one its framing was first
    /// judged at, and a foreign front is never one the reader frames a unit
    /// behind: when that front is weighed and foreign, the framing it lost
    /// follows from it and is not weighed again ([`Self::weighs_framing`]).
    pub(crate) fn observe_stream_front(
        &mut self,
        direction: Direction,
        byte: u8,
        integrity: Option<Integrity>,
    ) {
        let own = wz_codecs::wire_const::is_wire_front(byte);
        let seat = usize::from(direction == Direction::B);
        if self.framing_settled_by_front[seat].is_none() {
            self.framing_settled_by_front[seat] = Some(!own && integrity.is_some());
        }
        if let Some(integrity) = integrity {
            self.record(Observation::WireFront { own, integrity });
        }
    }

    /// Whether `direction`'s first framing is weighed: not when the first front
    /// of its chain was weighed and foreign, as the capture hands such fronts
    /// over (`LinkIngest::observe_stream_front`).
    pub fn weighs_framing(&self, direction: Direction) -> bool {
        self.framing_settled_by_front[usize::from(direction == Direction::B)] != Some(true)
    }

    /// One scouting datagram's decode, for the evidence alone: a Scout or a
    /// Hello names a node in the census, never a session. `whole` is whether the
    /// message took the whole datagram, which is `datagram_len` bytes. A scouting
    /// datagram is a framing unit of one message. `integrity` is what the
    /// datagram's checksums said, as for [`Self::observe_unit_weighed`].
    pub(crate) fn observe_scouting(
        &mut self,
        frame: &Result<ScoutingFrame, InboundParseError>,
        whole: bool,
        datagram_len: usize,
        integrity: Option<Integrity>,
    ) {
        let announced = frame.as_ref().map(ScoutingFrame::announced_version);
        self.versions.observe(announced, whole);
        if let (true, Ok(Some(version))) = (whole, announced) {
            self.observe_version(version, integrity);
        }
        let reading = UnitReading::of_scouting(frame, whole);
        self.readings.observe(reading, datagram_len);
        self.observe_reading(reading);
    }

    /// What the flow's version-bearing messages said.
    pub fn versions(&self) -> VersionEvidence {
        self.versions
    }

    /// A scouting message of the flow refused as another version, travelling
    /// `direction`: what its decode read, and whether its datagram was
    /// addressed to an endpoint the capture saw send a Scout
    /// ([`crate::foreign_zenoh`]).
    pub(crate) fn observe_foreign_scouting(
        &mut self,
        message: &wz_session_core::foreign_version::ForeignVersionMessage,
        direction: Direction,
        answers_a_scout: bool,
    ) {
        self.foreign
            .observe_scouting(message, direction, self.packet, answers_a_scout);
    }

    /// An ICMP or ICMPv6 error quoted a packet of this flow.
    pub(crate) fn observe_control_error(&mut self, error: crate::control::FlowError) {
        self.control_errors.observe(error);
    }

    /// The ICMP and ICMPv6 errors that quoted a packet of this flow.
    pub fn control_errors(&self) -> &crate::control::FlowErrors {
        &self.control_errors
    }

    /// One packet of the flow, travelling from `low` (`a_to_b`) or not: what
    /// its IP header and frame said, its checksums, and whether it carried a
    /// TCP RST.
    pub(crate) fn observe_ip(
        &mut self,
        a_to_b: bool,
        ip: &crate::link::IpFacts,
        checksums: &crate::link::Checksums,
        rst: bool,
    ) {
        self.ip_facts
            .observe(a_to_b, self.packet, ip, checksums, rst);
    }

    /// Let go of the interfaces kept for the packets numbered below `packet`,
    /// as a release of the flow's packets lets go of the rest of them.
    pub(crate) fn release_interfaces_before(&mut self, packet: u64) {
        self.ip_facts.release_before(packet);
    }

    /// What the flow's IP headers and frames said, per direction.
    pub fn ip_facts(&self) -> &crate::ip_facts::FlowFacts {
        &self.ip_facts
    }

    /// One TCP segment of the flow, at the capture's `at_ns`, and whether it
    /// was a transmission or a copy read off another interface
    /// ([`crate::tcp_facts::TcpFacts::observe_sighting`]).
    pub(crate) fn observe_tcp(
        &mut self,
        segment: &crate::link::Segment<'_>,
        at_ns: Option<u64>,
    ) -> crate::tcp::Sighting {
        self.tcp_facts.observe_sighting(segment, at_ns)
    }

    /// What the flow's TCP connection did; empty for a flow that is not TCP.
    pub fn tcp_facts(&self) -> &crate::tcp_facts::TcpFacts {
        &self.tcp_facts
    }

    /// Whether the flow is zenoh of a version this reader does not read.
    pub fn foreign_zenoh(&self) -> Option<&crate::foreign_zenoh::Recognition> {
        self.foreign.recognition()
    }

    /// The flow's evidence for the zenoh test now: what was observed, and what
    /// the flow's sessions (`sessions`, as they stand) counted in the packet not
    /// yet settled ([`SessionObservations`]: the SN steps and how each stream
    /// direction's framing was first judged).
    pub fn evidence(&self, sessions: SessionObservations) -> ZenohEvidence {
        let mut evidence = self.observed.clone();
        for observation in self.session_observations_since(sessions) {
            evidence.observe(observation, self.packet);
        }
        evidence
    }

    /// How the flow's framing units read.
    pub fn readings(&self) -> ReadingEvidence {
        self.readings
    }

    /// The instant of the first packet of this flow, if any packet had a clock.
    pub fn first_ns(&self) -> Option<u64> {
        self.first_ns
    }

    /// The instant of the last packet of this flow, if any packet had a clock.
    pub fn last_ns(&self) -> Option<u64> {
        self.last_ns
    }

    /// The zid the Init of `direction` named, where the capture holds one, and
    /// whether that Init was an InitAck.
    pub fn named(&self, direction: Direction) -> Option<(&[u8], bool)> {
        let seat = usize::from(direction == Direction::B);
        self.named[seat]
            .as_ref()
            .map(|(zid, ack)| (zid.as_slice(), *ack))
    }

    /// The two nodes of this flow, where BOTH directions named themselves and
    /// they are two nodes, as `[A, B]`.
    ///
    /// The node plane's own rule for a link (`NodeCensus::links`): one Init
    /// proves a node sent one and does not prove a session, and a flow whose two
    /// Inits name the same node is not two nodes talking.
    pub fn pair(&self) -> Option<[&[u8]; 2]> {
        let a = self.named(Direction::A)?.0;
        let b = self.named(Direction::B)?.0;
        (a != b).then_some([a, b])
    }

    /// Who initiated, from what the Inits say. See [`Roles`].
    pub fn roles(&self) -> Roles {
        let mut initiator: Option<Vec<u8>> = None;
        let mut acceptor: Option<Vec<u8>> = None;
        for direction in [Direction::A, Direction::B] {
            let Some((zid, is_ack)) = self.named(direction) else {
                continue;
            };
            let slot = if is_ack {
                &mut acceptor
            } else {
                &mut initiator
            };
            if slot.is_some() {
                return Roles::Contradicted;
            }
            *slot = Some(zid.to_vec());
        }
        Roles::Settled {
            initiator,
            acceptor,
        }
    }

    /// Whether the flow was seen on a link that has no handshake.
    pub fn handshake_absent(&self) -> bool {
        self.handshake_absent
    }

    /// Whether the flow produced a zenoh transport message of a known kind.
    pub fn understood(&self) -> bool {
        self.understood
    }
}

/// WHY a cell of a row or of a flow object is `null`: the closed set of
/// reasons, one word each.
///
/// Each one is something the code can distinguish rather than a word a consumer
/// might like to read:
///
/// * `not_in_capture` -- the message that would state the value is not among
///   the bytes this reader was given (a capture that began after the handshake);
/// * `encrypted` -- the flow is an encrypted transport this reader holds no keys
///   for, so what would state the value is unreadable;
/// * `no_matching_key` -- the flow is encrypted, key material reached the
///   decryption pass, and none of it named the flow's connection;
/// * `no_clock` -- no packet of the flow carried a timestamp;
/// * `mixed` -- the evidence does not agree on one value: the row groups several
///   flows and they disagree, or one flow's own Inits do (both directions sent an
///   InitSyn), so no one value is the session's;
/// * `no_sequence` -- the link numbers no bytes on the wire, so a segment cannot
///   be seen to repeat or to arrive early: a datagram link (UDP, raweth), the
///   serial line, and AF_VSOCK, whose stream this reader numbers itself as it
///   arrives;
/// * `not_encrypted` -- the flow is not TLS or QUIC, so there is nothing for a
///   decryption pass to open or to have opened with;
/// * `not_yet_known` -- a decryption verdict is still pending: keys reached the
///   pass and it has not judged the flow, or it accepted the flow's keys and
///   nothing has opened yet, or the flow belongs to a feed that has not ended;
/// * `not_opened` -- the pass did not open the flow, so no secret opened it
///   from anywhere.
///
/// An `evicted` reason is deliberately absent. A flow the table's ceiling evicts
/// has no row at all, so no cell can say it; the loss is stated once for the
/// document, by `dropped_by_limits`, and the flow's stream anomaly counts by
/// `evicted_stream_anomalies` ([`Dissection::evicted_stream_anomalies`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unstated {
    /// The handshake that would state it is not in the capture.
    NotInCapture,
    /// The flow is encrypted and unreadable here: no key material reached the
    /// decryption pass, or what reached it did not open the flow for a reason
    /// other than naming no key for its connection ([`Self::NoMatchingKey`]).
    Encrypted,
    /// No packet of the flow carried a timestamp.
    NoClock,
    /// The flows of the row disagree.
    Mixed,
    /// The link numbers no bytes on the wire.
    NoSequence,
    /// The flow is encrypted, key material was handed to the decryption pass,
    /// and none of it named this flow's connection.
    NoMatchingKey,
    /// The flow is not TLS or QUIC: there is nothing to decrypt.
    NotEncrypted,
    /// The decryption verdict is still pending.
    NotYetKnown,
    /// The decryption pass did not open the flow.
    NotOpened,
}

impl Unstated {
    /// The word this reason is written as.
    pub const fn name(self) -> &'static str {
        match self {
            Unstated::NotInCapture => "not_in_capture",
            Unstated::Encrypted => "encrypted",
            Unstated::NoClock => "no_clock",
            Unstated::Mixed => "mixed",
            Unstated::NoSequence => "no_sequence",
            Unstated::NoMatchingKey => "no_matching_key",
            Unstated::NotEncrypted => "not_encrypted",
            Unstated::NotYetKnown => "not_yet_known",
            Unstated::NotOpened => "not_opened",
        }
    }

    /// Every reason, from an exhaustive match so the array cannot fall behind
    /// the enum.
    pub fn all() -> [Unstated; 9] {
        let one = |u: Unstated| match u {
            Unstated::NotInCapture => Unstated::NotInCapture,
            Unstated::Encrypted => Unstated::Encrypted,
            Unstated::NoClock => Unstated::NoClock,
            Unstated::Mixed => Unstated::Mixed,
            Unstated::NoSequence => Unstated::NoSequence,
            Unstated::NoMatchingKey => Unstated::NoMatchingKey,
            Unstated::NotEncrypted => Unstated::NotEncrypted,
            Unstated::NotYetKnown => Unstated::NotYetKnown,
            Unstated::NotOpened => Unstated::NotOpened,
        };
        [
            one(Unstated::NotInCapture),
            one(Unstated::Encrypted),
            one(Unstated::NoClock),
            one(Unstated::Mixed),
            one(Unstated::NoSequence),
            one(Unstated::NoMatchingKey),
            one(Unstated::NotEncrypted),
            one(Unstated::NotYetKnown),
            one(Unstated::NotOpened),
        ]
    }

    /// Every word, sorted, which is the form a document declares a family in.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|u| u.name()).collect();
        words.sort_unstable();
        words
    }
}

/// The cells that can be `null`: a row's, and one of each flow object of a row
/// ([`Self::on_flow`]). A cell that is `null` is named, with its reason, in the
/// `unstated` list of the object it sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    /// `initiator`, the zid of the InitSyn's sender.
    Initiator,
    /// `acceptor`, the zid of the InitAck's sender.
    Acceptor,
    /// `link`, the kind of link.
    Link,
    /// `phase`, how far the session got.
    Phase,
    /// `first_seen_ts_ns`.
    FirstSeen,
    /// `last_seen_ts_ns`.
    LastSeen,
    /// `frames`.
    Frames,
    /// `stream_anomalies`, a cell of a flow object.
    StreamAnomalies,
    /// `decryption`, a cell of a flow object: what the decryption pass made of
    /// the flow ([`DecryptionOutcome`]).
    Decryption,
    /// `key_source`, a cell of a flow object: where the secrets that opened
    /// the flow came from ([`KeySource`]).
    KeySource,
}

impl Cell {
    /// Every cell, from an exhaustive match so the array cannot fall behind the
    /// enum: a cell added later fails to compile here.
    pub fn all() -> [Cell; 10] {
        let one = |c: Cell| match c {
            Cell::Initiator => Cell::Initiator,
            Cell::Acceptor => Cell::Acceptor,
            Cell::Link => Cell::Link,
            Cell::Phase => Cell::Phase,
            Cell::FirstSeen => Cell::FirstSeen,
            Cell::LastSeen => Cell::LastSeen,
            Cell::Frames => Cell::Frames,
            Cell::StreamAnomalies => Cell::StreamAnomalies,
            Cell::Decryption => Cell::Decryption,
            Cell::KeySource => Cell::KeySource,
        };
        [
            one(Cell::Initiator),
            one(Cell::Acceptor),
            one(Cell::Link),
            one(Cell::Phase),
            one(Cell::FirstSeen),
            one(Cell::LastSeen),
            one(Cell::Frames),
            one(Cell::StreamAnomalies),
            one(Cell::Decryption),
            one(Cell::KeySource),
        ]
    }

    /// The key of the cell itself.
    pub const fn key(self) -> &'static str {
        match self {
            Cell::Initiator => "initiator",
            Cell::Acceptor => "acceptor",
            Cell::Link => "link",
            Cell::Phase => "phase",
            Cell::FirstSeen => "first_seen_ts_ns",
            Cell::LastSeen => "last_seen_ts_ns",
            Cell::Frames => "frames",
            Cell::StreamAnomalies => "stream_anomalies",
            Cell::Decryption => "decryption",
            Cell::KeySource => "key_source",
        }
    }

    /// Whether the cell sits on each flow object of a row rather than on the
    /// row. A cell of the flow has no row-level twin when its value is a
    /// statement about one direction of one flow: the rows of a session over
    /// several links have no one `low` end to orient a sum by. The two
    /// decryption cells are the flow's for the same reason: a pass opens a
    /// connection, and one session's links may be opened differently.
    pub const fn on_flow(self) -> bool {
        match self {
            Cell::StreamAnomalies | Cell::Decryption | Cell::KeySource => true,
            Cell::Initiator
            | Cell::Acceptor
            | Cell::Link
            | Cell::Phase
            | Cell::FirstSeen
            | Cell::LastSeen
            | Cell::Frames => false,
        }
    }

    /// Every key, sorted, which is the form a document declares the `cell`
    /// family in.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|c| c.key()).collect();
        words.sort_unstable();
        words
    }

    /// The reasons this cell can carry, and no others.
    ///
    /// The document declares ONE `reason` family for the whole row, because the
    /// declaration machinery holds a family to at least two words and a cell
    /// that can carry exactly one (`link`, `phase`, the two instants, `frames`)
    /// has no family of its own to be held to. What a cell can say is therefore
    /// stated HERE and in the header, and a test holds every row of every
    /// fixture to it: a cell saying a reason that is not in its list fails
    /// there, so a consumer reading the header's table is told the truth.
    pub const fn reasons(self) -> &'static [Unstated] {
        match self {
            Cell::Initiator | Cell::Acceptor => &[
                Unstated::NotInCapture,
                Unstated::Encrypted,
                Unstated::NoMatchingKey,
                Unstated::Mixed,
            ],
            Cell::Link => &[Unstated::Mixed],
            Cell::Phase | Cell::Frames => &[Unstated::Encrypted, Unstated::NoMatchingKey],
            Cell::FirstSeen | Cell::LastSeen => &[Unstated::NoClock],
            Cell::StreamAnomalies => &[Unstated::NoSequence],
            Cell::Decryption => &[Unstated::NotEncrypted, Unstated::NotYetKnown],
            Cell::KeySource => &[
                Unstated::NotEncrypted,
                Unstated::NotOpened,
                Unstated::NotYetKnown,
            ],
        }
    }
}

/// What the decryption pass made of one TLS or QUIC flow: the finer verdict
/// behind a flow's `encrypted` cell, the closed set.
///
/// `encrypted` says whether the session was recovered; this says what became
/// of the keys, and each word sends a reader to a different remedy:
///
/// * `opened` -- the pass opened the flow: a TLS record opened under keys the
///   opener accepted, or a QUIC stream or datagram was recovered;
/// * `no_keys` -- no key material reached the pass at all: bring a key log;
/// * `no_matching_key` -- key material reached the pass and none of it names
///   this connection: bring the key log of THIS connection;
/// * `keys_refused` -- the connection's keys were found and a record or packet
///   did not open under them (most often a key change the log does not cover);
/// * `key_for_one_direction` -- the connection's keys were found and cover one
///   of its two directions: bring the other peer's key log;
/// * `handshake_not_seen` -- the capture holds no handshake to match a key by:
///   capture from the connection's start;
/// * `not_supported` -- the flow uses a protocol this pass does not open: a TLS
///   suite outside [`crate::tls::OPENABLE_SUITES`], or a QUIC version the
///   opener has no key schedule for. Decided before keys are asked about;
/// * `record_not_held` -- a TLS record the pass had to open was no longer held.
///
/// A verdict wz cannot give yet is not one of these: it is the unstated reason
/// `not_yet_known`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecryptionOutcome {
    /// The pass opened the flow.
    Opened,
    /// No key material reached the pass.
    NoKeys,
    /// Key material reached the pass and none named this connection.
    NoMatchingKey,
    /// The connection's keys did not open a record or a packet.
    KeysRefused,
    /// The connection's keys cover one of its two directions.
    KeyForOneDirection,
    /// No handshake in the capture to match a key by.
    HandshakeNotSeen,
    /// A protocol this pass does not open.
    NotSupported,
    /// A record the pass had to open was no longer held.
    RecordNotHeld,
}

impl DecryptionOutcome {
    /// The word this outcome is written as.
    pub const fn name(self) -> &'static str {
        match self {
            DecryptionOutcome::Opened => "opened",
            DecryptionOutcome::NoKeys => "no_keys",
            DecryptionOutcome::NoMatchingKey => "no_matching_key",
            DecryptionOutcome::KeysRefused => "keys_refused",
            DecryptionOutcome::KeyForOneDirection => "key_for_one_direction",
            DecryptionOutcome::HandshakeNotSeen => "handshake_not_seen",
            DecryptionOutcome::NotSupported => "not_supported",
            DecryptionOutcome::RecordNotHeld => "record_not_held",
        }
    }

    /// Every outcome, from an exhaustive match so the array cannot fall behind
    /// the enum.
    pub fn all() -> [DecryptionOutcome; 8] {
        let one = |o: DecryptionOutcome| match o {
            DecryptionOutcome::Opened => DecryptionOutcome::Opened,
            DecryptionOutcome::NoKeys => DecryptionOutcome::NoKeys,
            DecryptionOutcome::NoMatchingKey => DecryptionOutcome::NoMatchingKey,
            DecryptionOutcome::KeysRefused => DecryptionOutcome::KeysRefused,
            DecryptionOutcome::KeyForOneDirection => DecryptionOutcome::KeyForOneDirection,
            DecryptionOutcome::HandshakeNotSeen => DecryptionOutcome::HandshakeNotSeen,
            DecryptionOutcome::NotSupported => DecryptionOutcome::NotSupported,
            DecryptionOutcome::RecordNotHeld => DecryptionOutcome::RecordNotHeld,
        };
        [
            one(DecryptionOutcome::Opened),
            one(DecryptionOutcome::NoKeys),
            one(DecryptionOutcome::NoMatchingKey),
            one(DecryptionOutcome::KeysRefused),
            one(DecryptionOutcome::KeyForOneDirection),
            one(DecryptionOutcome::HandshakeNotSeen),
            one(DecryptionOutcome::NotSupported),
            one(DecryptionOutcome::RecordNotHeld),
        ]
    }

    /// Every word, sorted.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|o| o.name()).collect();
        words.sort_unstable();
        words
    }

    /// A TLS flow's outcome, by the first rule that holds:
    ///
    /// 1. a ServerHello that negotiated a suite outside
    ///    [`crate::tls::OPENABLE_SUITES`] is `not_supported`, whatever the keys;
    /// 2. a flow no pass has judged is pending where key material reached a
    ///    pass, and `no_keys` where none did;
    /// 3. a refusal is the outcome its reason names;
    /// 4. a flow whose keys were accepted is `opened` once a record opened in
    ///    either direction, and pending until then.
    ///
    /// The refusal read is the flow's first, as the report's one-word summary
    /// is.
    pub(crate) fn of_tls(
        state: &crate::tls::TlsFlowState,
        keys_reached: bool,
    ) -> Stated<DecryptionOutcome> {
        use crate::tls::NotDecrypted;
        if state
            .suite
            .is_some_and(|suite| !crate::tls::OPENABLE_SUITES.contains(&suite))
        {
            return Ok(DecryptionOutcome::NotSupported);
        }
        match state.outcome {
            None if keys_reached => Err(Unstated::NotYetKnown),
            None => Ok(DecryptionOutcome::NoKeys),
            Some(Some(reason)) => Ok(match reason {
                NotDecrypted::NoKeysSupplied => DecryptionOutcome::NoKeys,
                NotDecrypted::NoSessionIdentity => DecryptionOutcome::HandshakeNotSeen,
                NotDecrypted::NoKeyForSession => DecryptionOutcome::NoMatchingKey,
                NotDecrypted::RecordRefusedKeys { .. } => DecryptionOutcome::KeysRefused,
                NotDecrypted::NoKeyForDirection { .. } => DecryptionOutcome::KeyForOneDirection,
                NotDecrypted::RecordNotHeld { .. } => DecryptionOutcome::RecordNotHeld,
            }),
            Some(None) if state.opened.iter().any(|&n| n > 0) => Ok(DecryptionOutcome::Opened),
            Some(None) => Err(Unstated::NotYetKnown),
        }
    }

    /// A QUIC flow's outcome, by the first rule that holds:
    ///
    /// 1. a version the opener does not open is `not_supported`;
    /// 2. a stream or a datagram recovered is `opened` (the test `encrypted`
    ///    reads `decrypted_quic` by);
    /// 3. a flow whose identity is unknown (no ClientHello read, none adopted)
    ///    is pending while its feed has not ended, and `handshake_not_seen`
    ///    once it has;
    /// 4. no key material at all is `no_keys`;
    /// 5. keys that were not installed are `no_matching_key`;
    /// 6. a packet refused under the key log's keys is `keys_refused`;
    /// 7. one direction refused for want of a key while the other opened past
    ///    its Initial space is `key_for_one_direction`;
    /// 8. anything else is pending.
    ///
    /// A flow no pass has said anything about is `opened` where something was
    /// recovered (a caller fed it), and otherwise read as rule 2 of
    /// [`Self::of_tls`] reads an unjudged TLS flow.
    pub(crate) fn of_quic(
        finding: Option<&crate::quic::QuicKeyFinding>,
        recovered: bool,
        keys_reached: bool,
    ) -> Stated<DecryptionOutcome> {
        let Some(found) = finding else {
            return if recovered {
                Ok(DecryptionOutcome::Opened)
            } else if keys_reached {
                Err(Unstated::NotYetKnown)
            } else {
                Ok(DecryptionOutcome::NoKeys)
            };
        };
        if found.version_refused {
            return Ok(DecryptionOutcome::NotSupported);
        }
        if recovered {
            return Ok(DecryptionOutcome::Opened);
        }
        if !found.identity {
            return if found.pending {
                Err(Unstated::NotYetKnown)
            } else {
                Ok(DecryptionOutcome::HandshakeNotSeen)
            };
        }
        if !keys_reached {
            return Ok(DecryptionOutcome::NoKeys);
        }
        if !found.keys_installed {
            return Ok(DecryptionOutcome::NoMatchingKey);
        }
        if found.refused_under_keys.iter().any(|&r| r) {
            return Ok(DecryptionOutcome::KeysRefused);
        }
        let one_way =
            |keyless: usize| found.no_keys[keyless] && found.opened_past_initial[1 - keyless];
        if one_way(0) || one_way(1) {
            return Ok(DecryptionOutcome::KeyForOneDirection);
        }
        Err(Unstated::NotYetKnown)
    }
}

/// A flow's two decryption cells, decided together so that a source is never
/// stated for a flow the pass did not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Opening {
    decryption: Stated<DecryptionOutcome>,
    key_source: Stated<KeySource>,
}

impl Opening {
    /// The cells of a flow that is not TLS or QUIC.
    fn not_encrypted() -> Self {
        Self {
            decryption: Err(Unstated::NotEncrypted),
            key_source: Err(Unstated::NotEncrypted),
        }
    }

    /// The cells of an encrypted flow the pass made `decryption` of, with the
    /// source its opener named. The source is stated only where the flow
    /// opened; an opened flow whose source no pass recorded (a caller fed it
    /// without a pass) is pending rather than guessed.
    fn of(decryption: Stated<DecryptionOutcome>, source: Option<KeySource>) -> Self {
        let key_source = match decryption {
            Ok(DecryptionOutcome::Opened) => source.ok_or(Unstated::NotYetKnown),
            Ok(_) => Err(Unstated::NotOpened),
            Err(reason) => Err(reason),
        };
        Self {
            decryption,
            key_source,
        }
    }
}

/// A stream flow's anomaly counters, one set per direction of its flow key.
///
/// Read off the flow's two assemblers when the table is built, the fields
/// [`crate::DissectionHealth`] sums: what an assembler counted it keeps for the
/// flow's life, so a retention ceiling moves none of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirectedAnomalies {
    /// From the flow key's `low` endpoint toward `high` ([`Direction::A`]).
    pub low_to_high: StreamAnomalies,
    /// From `high` toward `low` ([`Direction::B`]).
    pub high_to_low: StreamAnomalies,
}

impl DirectedAnomalies {
    /// One stream flow's, from its two assemblers, where its link numbers its
    /// bytes: TCP. An AF_VSOCK flow is a stream as well, and its assemblers
    /// are fed a sequence this reader writes as the bytes arrive, so a repeat
    /// or an early segment cannot occur on it and a zero would be no reading.
    pub fn of(flow: &FlowDissection) -> Stated<Self> {
        match flow.flow.link() {
            LinkKind::Tcp => Ok(Self {
                low_to_high: flow.low_to_high.anomalies(),
                high_to_low: flow.high_to_low.anomalies(),
            }),
            LinkKind::Vsock | LinkKind::Udp | LinkKind::RawEth | LinkKind::Serial => {
                Err(Unstated::NoSequence)
            }
        }
    }

    /// Both directions together.
    pub fn both(self) -> StreamAnomalies {
        self.low_to_high.and(self.high_to_low)
    }
}

/// A value of a row, or the reason it cannot be stated.
pub type Stated<T> = Result<T, Unstated>;

/// Whether the zenoh session is in the clear, and if not what became of it.
///
/// The vocabulary is closed and every word is a finding this reader can make:
///
/// * `clear` -- zenoh transport messages were decoded from the flow's own bytes;
/// * `encrypted_unreadable` -- the flow is TLS or QUIC and nothing was decrypted;
/// * `decrypted_tls`, `decrypted_quic` -- the flow was encrypted and a decryption
///   pass recovered the session. This crate holds no cipher, so a row says
///   these only over a dissection a caller decrypted before asking (the C ABI's
///   doors and the command line run `wz_tls_record::pass` first);
/// * `unknown` -- nothing was decoded and nothing says the flow is encrypted, so
///   the flow may be zenoh this reader could not read or may be something else;
/// * `mixed` -- the row groups flows that differ.
///
/// The detection is the report's (`Framing::Encrypted` for TLS, the QUIC census
/// for QUIC) and nothing here recognises a second way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encryption {
    /// Decoded from cleartext.
    Clear,
    /// Decrypted from QUIC.
    DecryptedQuic,
    /// Decrypted from TLS.
    DecryptedTls,
    /// Encrypted, and no key was applied.
    EncryptedUnreadable,
    /// The row's flows differ.
    Mixed,
    /// Not decided.
    Unknown,
}

impl Encryption {
    /// The word this finding is written as.
    pub const fn name(self) -> &'static str {
        match self {
            Encryption::Clear => "clear",
            Encryption::DecryptedQuic => "decrypted_quic",
            Encryption::DecryptedTls => "decrypted_tls",
            Encryption::EncryptedUnreadable => "encrypted_unreadable",
            Encryption::Mixed => "mixed",
            Encryption::Unknown => "unknown",
        }
    }

    /// Every finding, from an exhaustive match.
    pub fn all() -> [Encryption; 6] {
        let one = |e: Encryption| match e {
            Encryption::Clear => Encryption::Clear,
            Encryption::DecryptedQuic => Encryption::DecryptedQuic,
            Encryption::DecryptedTls => Encryption::DecryptedTls,
            Encryption::EncryptedUnreadable => Encryption::EncryptedUnreadable,
            Encryption::Mixed => Encryption::Mixed,
            Encryption::Unknown => Encryption::Unknown,
        };
        [
            one(Encryption::Clear),
            one(Encryption::DecryptedQuic),
            one(Encryption::DecryptedTls),
            one(Encryption::EncryptedUnreadable),
            one(Encryption::Mixed),
            one(Encryption::Unknown),
        ]
    }

    /// Every word, sorted.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|e| e.name()).collect();
        words.sort_unstable();
        words
    }
}

/// How a flow's two halves, `a` and `b`, were told apart, the closed set.
///
/// A flow read off addresses has its halves by its endpoints, and the word says
/// so. The serial line has no addresses: its halves are its capture interfaces,
/// one per wire, and which interface is which end is a separate finding (see
/// [`crate::serial`]). A reader that showed a serial line's `a` as a measured
/// direction when it is a convention, or when one interface carried both wires,
/// would be reporting a guess as a fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectionBasis {
    /// The flow's two endpoints: `a` runs from the lower to the higher.
    Endpoints,
    /// A serial handshake frame named the interface the initiator sent on, and
    /// that interface's frames are `a`.
    Handshake,
    /// No serial handshake frame settled it, so the first interface the capture
    /// holds is `a`: a convention, not a measurement.
    InterfaceOrder,
    /// One interface carried both wires of the serial line, so nothing in the
    /// capture separates the directions; every message reads `a`.
    Unknown,
}

impl DirectionBasis {
    /// The word this finding is written as.
    pub const fn name(self) -> &'static str {
        match self {
            DirectionBasis::Endpoints => "endpoints",
            DirectionBasis::Handshake => "handshake",
            DirectionBasis::InterfaceOrder => "interface_order",
            DirectionBasis::Unknown => "unknown",
        }
    }

    /// Every finding, from an exhaustive match.
    pub fn all() -> [DirectionBasis; 4] {
        let one = |b: DirectionBasis| match b {
            DirectionBasis::Endpoints => DirectionBasis::Endpoints,
            DirectionBasis::Handshake => DirectionBasis::Handshake,
            DirectionBasis::InterfaceOrder => DirectionBasis::InterfaceOrder,
            DirectionBasis::Unknown => DirectionBasis::Unknown,
        };
        [
            one(DirectionBasis::Endpoints),
            one(DirectionBasis::Handshake),
            one(DirectionBasis::InterfaceOrder),
            one(DirectionBasis::Unknown),
        ]
    }

    /// Every word, sorted.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|b| b.name()).collect();
        words.sort_unstable();
        words
    }

    /// What a serial line's census says about its halves.
    ///
    /// One interface is checked first: a handshake read off the only interface
    /// names a role, and still every frame of both wires came off it.
    pub fn of_serial(census: &crate::serial::SerialCensus) -> Self {
        if census.direction_unattributed {
            DirectionBasis::Unknown
        } else if census.roles_witnessed {
            DirectionBasis::Handshake
        } else {
            DirectionBasis::InterfaceOrder
        }
    }
}

/// Why a flow is not a row, the closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The link has no handshake: a multicast group, or raweth.
    MulticastGroup,
    /// Only discovery messages (Scout, Hello) were decoded from the flow.
    ScoutingOnly,
}

impl Why {
    /// The word this reason is written as.
    pub const fn name(self) -> &'static str {
        match self {
            Why::MulticastGroup => "multicast_group",
            Why::ScoutingOnly => "scouting_only",
        }
    }

    /// Every reason, from an exhaustive match.
    pub fn all() -> [Why; 2] {
        let one = |w: Why| match w {
            Why::MulticastGroup => Why::MulticastGroup,
            Why::ScoutingOnly => Why::ScoutingOnly,
        };
        [one(Why::MulticastGroup), one(Why::ScoutingOnly)]
    }

    /// Every word, sorted.
    pub fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = Self::all().iter().map(|w| w.name()).collect();
        words.sort_unstable();
        words
    }
}

/// How many flows were left out of the rows, by reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Excluded {
    /// Flows on a link with no handshake.
    pub multicast_group: u64,
    /// Flows that carried only discovery.
    pub scouting_only: u64,
}

impl Excluded {
    /// The count for one reason.
    pub fn count(&self, why: Why) -> u64 {
        match why {
            Why::MulticastGroup => self.multicast_group,
            Why::ScoutingOnly => self.scouting_only,
        }
    }

    fn note(&mut self, why: Why) {
        match why {
            Why::MulticastGroup => self.multicast_group += 1,
            Why::ScoutingOnly => self.scouting_only += 1,
        }
    }
}

/// One flow that is part of a session, with what the flow alone says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The flow the link was read off.
    pub flow: FlowKey,
    /// The kind of link.
    pub kind: LinkKind,
    /// Whether the session is in the clear.
    pub encryption: Encryption,
    /// What the decryption pass made of the flow, or why that is not stated
    /// (`not_encrypted`, `not_yet_known`).
    pub decryption: Stated<DecryptionOutcome>,
    /// Where the secrets that opened the flow came from, or why that is not
    /// stated (`not_encrypted`, `not_opened`, `not_yet_known`).
    pub key_source: Stated<KeySource>,
    /// The session phase, or why it is not stated.
    pub phase: Stated<SessionPhase>,
    /// Messages ever produced for the flow, or why they are not stated.
    pub frames: Stated<u64>,
    /// Bytes the flow carried.
    pub bytes: u64,
    /// The first packet's instant.
    pub first_ns: Option<u64>,
    /// The last packet's instant.
    pub last_ns: Option<u64>,
    /// The InitSyn's sender, or why the flow does not say.
    pub initiator: Stated<Vec<u8>>,
    /// The InitAck's sender, or why the flow does not say.
    pub acceptor: Stated<Vec<u8>>,
    /// The two nodes both directions named, in zid order, where both did: the
    /// session this flow belongs to. `None` leaves the flow a row of its own.
    pub pair: Option<(Vec<u8>, Vec<u8>)>,
    /// What the flow's version-bearing messages said.
    pub versions: VersionEvidence,
    /// The flow's evidence for the zenoh test.
    pub evidence: ZenohEvidence,
    /// How the flow's framing units read.
    pub readings: ReadingEvidence,
    /// The flow's stream anomaly counters per direction, or why the link has
    /// none ([`DirectedAnomalies::of`]).
    pub stream_anomalies: Stated<DirectedAnomalies>,
    /// How the flow's two halves were told apart.
    pub direction_basis: DirectionBasis,
}

/// One row: a session, or a flow whose session is not known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    /// The zid of the end that sent the InitSyn.
    pub initiator: Stated<Vec<u8>>,
    /// The zid of the end that sent the InitAck.
    pub acceptor: Stated<Vec<u8>>,
    /// The kind of link, when every flow of the row is the same kind.
    pub link: Stated<LinkKind>,
    /// How far the session got.
    pub phase: Stated<SessionPhase>,
    /// Whether the session is in the clear.
    pub encryption: Encryption,
    /// The earliest packet of any flow of the row.
    pub first_seen_ns: Stated<u64>,
    /// The latest packet of any flow of the row.
    pub last_seen_ns: Stated<u64>,
    /// Messages ever produced, summed over the flows.
    pub frames: Stated<u64>,
    /// Bytes carried, summed over the flows.
    pub bytes: u64,
    /// What the flows' version-bearing messages said, together.
    pub versions: VersionEvidence,
    /// The row's evidence for the zenoh test. A row of a pair is a test of its
    /// own over what its flows observed from the packet after each named the
    /// pair (`docs/flow-zenoh-verdict.md` §6.8, D7); a row of one flow that
    /// names no pair is that flow's evidence.
    pub evidence: ZenohEvidence,
    /// How the flows' framing units read, together.
    pub readings: ReadingEvidence,
    /// The flows, in the order the dissection holds them.
    pub links: Vec<Link>,
}

/// The table: its rows and the flows that are not rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTable {
    /// One per session, in the order the dissection first met each.
    pub rows: Vec<SessionRow>,
    /// What was left out.
    pub excluded: Excluded,
}

/// The phases in the order a session moves through them, for the one rule that
/// compares them. `Closed` is not on this scale: it is where a session ENDS, not
/// a step further than `Established`.
fn progress(phase: SessionPhase) -> u8 {
    match phase {
        SessionPhase::Unseen => 0,
        SessionPhase::HalfInit => 1,
        SessionPhase::InitComplete => 2,
        SessionPhase::Established => 3,
        SessionPhase::Closed => 4,
    }
}

/// The phase of a session that spans several flows.
///
/// A session is over when EVERY flow of it is closed, and until then it is as far
/// as its furthest flow that is still open: one link closing while another
/// carries on is not the session closing. Over the flows of the session whose
/// phase is stated; `None` when none is.
fn combined_phase(phases: impl Iterator<Item = SessionPhase>) -> Option<SessionPhase> {
    let mut best_open: Option<SessionPhase> = None;
    let mut any = false;
    for phase in phases {
        any = true;
        if phase == SessionPhase::Closed {
            continue;
        }
        let further = match best_open {
            Some(held) => progress(phase) > progress(held),
            None => true,
        };
        if further {
            best_open = Some(phase);
        }
    }
    match (best_open, any) {
        (Some(phase), _) => Some(phase),
        (None, true) => Some(SessionPhase::Closed),
        (None, false) => None,
    }
}

/// The one value every item agrees on, or `Mixed`.
fn agreed<T: PartialEq + Clone>(items: impl Iterator<Item = Stated<T>>) -> Stated<T> {
    let mut found: Option<Stated<T>> = None;
    for item in items {
        match &found {
            None => found = Some(item),
            Some(held) if *held == item => {}
            Some(_) => return Err(Unstated::Mixed),
        }
    }
    found.unwrap_or(Err(Unstated::NotInCapture))
}

impl SessionRow {
    /// Fold the flows of one session into its row, whose evidence is
    /// `evidence`.
    fn of(links: Vec<Link>, evidence: ZenohEvidence) -> Self {
        let initiator = agreed(links.iter().map(|l| l.initiator.clone()));
        let acceptor = agreed(links.iter().map(|l| l.acceptor.clone()));
        let link = agreed(links.iter().map(|l| Ok(l.kind)));
        // No flow of the row stated its phase: every one is unreadable, and the
        // row gives their reason where they agree on one.
        let phase = combined_phase(links.iter().filter_map(|l| l.phase.ok())).ok_or_else(|| {
            let mut reasons = links.iter().filter_map(|l| l.phase.err());
            let first = reasons.next().unwrap_or(Unstated::Encrypted);
            if reasons.all(|r| r == first) {
                first
            } else {
                Unstated::Encrypted
            }
        });
        let encryption = match agreed(links.iter().map(|l| Ok(l.encryption))) {
            Ok(one) => one,
            Err(_) => Encryption::Mixed,
        };
        let first = links.iter().filter_map(|l| l.first_ns).min();
        let last = links.iter().filter_map(|l| l.last_ns).max();
        let frames = links
            .iter()
            .try_fold(0u64, |sum, l| l.frames.map(|n| sum.saturating_add(n)));
        let bytes = links
            .iter()
            .fold(0u64, |sum, l| sum.saturating_add(l.bytes));
        let versions = links
            .iter()
            .fold(VersionEvidence::default(), |sum, l| sum.and(l.versions));
        let readings = links
            .iter()
            .fold(ReadingEvidence::default(), |sum, l| sum.and(l.readings));
        SessionRow {
            initiator,
            acceptor,
            link,
            phase,
            encryption,
            first_seen_ns: first.ok_or(Unstated::NoClock),
            last_seen_ns: last.ok_or(Unstated::NoClock),
            frames,
            bytes,
            versions,
            evidence,
            readings,
            links,
        }
    }
}

/// The furthest phase over a set of sessions: a QUIC flow's own session and one
/// per stream.
fn furthest(phases: impl Iterator<Item = SessionPhase>) -> SessionPhase {
    combined_phase(phases).unwrap_or(SessionPhase::Unseen)
}

/// Every flow of the dissection that is a candidate for a row, in dissection
/// order: the stream flows, then the datagram flows, then the serial line.
fn links_of(d: &Dissection) -> (Vec<Link>, Excluded) {
    let mut links = Vec::new();
    let mut excluded = Excluded::default();
    let keys_reached = d.decryption_keys_reached();
    let clear = Opening::not_encrypted();

    for f in d.flows() {
        let frames = f.frames.produced();
        let (encryption, unread, opening) = match f.framing() {
            Framing::Encrypted(state) => {
                let opening = Opening::of(
                    DecryptionOutcome::of_tls(state, keys_reached),
                    state.key_source,
                );
                // The report's own finding: a decryption pass ran and left
                // nothing undecrypted. `None` there is `Some(None)` here.
                if matches!(state.outcome, Some(None)) {
                    (Encryption::DecryptedTls, Unstated::Encrypted, opening)
                } else {
                    (
                        Encryption::EncryptedUnreadable,
                        unread_reason(state),
                        opening,
                    )
                }
            }
            _ if f.ingest.understood() => (Encryption::Clear, Unstated::Encrypted, clear),
            _ => (Encryption::Unknown, Unstated::Encrypted, clear),
        };
        links.push(link_of(
            f.flow,
            encryption,
            opening,
            unread,
            f.session.context().phase,
            frames,
            f.residue().recovered,
            &f.ingest,
            f.session_observations(),
            DirectedAnomalies::of(f),
        ));
    }

    for f in d.datagram_flows() {
        let frames: u64 = f.frame_lists_with_origin().map(|(_, l)| l.produced()).sum();
        if f.ingest.handshake_absent() {
            let why = if frames == 0 && f.scouting.produced() > 0 {
                Why::ScoutingOnly
            } else {
                Why::MulticastGroup
            };
            excluded.note(why);
            continue;
        }
        if frames == 0 && f.scouting.produced() > 0 {
            excluded.note(Why::ScoutingOnly);
            continue;
        }
        let recovered_quic = !f.quic_streams.is_empty() || f.quic_datagrams.produced() > 0;
        let (encryption, opening) = if f.quic.is_some() {
            let finding = f.quic_key_finding();
            let opening = Opening::of(
                DecryptionOutcome::of_quic(finding.as_ref(), recovered_quic, keys_reached),
                finding.and_then(|found| found.key_source),
            );
            let encryption = if recovered_quic {
                Encryption::DecryptedQuic
            } else {
                Encryption::EncryptedUnreadable
            };
            (encryption, opening)
        } else if f.ingest.understood() {
            (Encryption::Clear, clear)
        } else {
            (Encryption::Unknown, clear)
        };
        let phase = furthest(
            core::iter::once(f.session.context().phase)
                .chain(f.quic_streams.iter().map(|s| s.session.context().phase)),
        );
        links.push(link_of(
            f.flow,
            encryption,
            opening,
            // The role cells of an unread QUIC flow keep the plain reason; its
            // finer finding is the flow's `decryption` cell.
            Unstated::Encrypted,
            phase,
            frames,
            f.residue().recovered,
            &f.ingest,
            f.session_observations(),
            Err(Unstated::NoSequence),
        ));
    }

    if let Some(census) = d.serial_census() {
        let frames = d.serial_frames.produced();
        let encryption = if d.serial_ingest.understood() {
            Encryption::Clear
        } else {
            Encryption::Unknown
        };
        let mut link = link_of(
            FlowKey::serial_line(),
            encryption,
            clear,
            Unstated::Encrypted,
            d.serial_session.context().phase,
            frames,
            census.bytes as u64,
            &d.serial_ingest,
            d.serial_session_observations(),
            Err(Unstated::NoSequence),
        );
        link.direction_basis = DirectionBasis::of_serial(&census);
        links.push(link);
    }
    (links, excluded)
}

/// Both directions' SN steps of one session together.
pub(crate) fn session_sn_steps(session: &wz_session_core::passive::PassiveSession) -> SnSteps {
    session
        .sn_steps(Direction::A)
        .and(session.sn_steps(Direction::B))
}

/// What a flow's sessions observed that the zenoh test weighs, both
/// directions and every session of the flow together: the SN steps
/// ([`wz_session_core::passive::PassiveSession::sn_steps`]) and the stream
/// directions whose framing was first judged held or lost
/// ([`wz_session_core::passive::PassiveSession::first_framing`]; a datagram
/// direction has no framing to judge).
///
/// A direction's framing is weighed only where the capture holds the
/// stream's START (a TCP direction synchronised from its SYN). A tap that
/// joins a stream later lands inside a unit nearly always, and a zenoh stream
/// joined there loses its framing as surely as bytes that are not zenoh's: the
/// observation would say how the capture began, not what the bytes are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionObservations {
    /// The SN steps.
    pub steps: SnSteps,
    /// Stream directions that framed a unit before they lost their framing.
    pub framing_held: u64,
    /// Stream directions that lost their framing first.
    pub framing_lost: u64,
}

impl SessionObservations {
    /// One session's, with its framing judged in the directions `weighed`
    /// (`A` then `B`): those whose start the capture holds, and whose framing
    /// does not follow from a front already weighed.
    pub fn of(session: &wz_session_core::passive::PassiveSession, weighed: [bool; 2]) -> Self {
        let mut out = Self {
            steps: session_sn_steps(session),
            ..Self::default()
        };
        for (direction, weigh) in [Direction::A, Direction::B].into_iter().zip(weighed) {
            match session.first_framing(direction).filter(|_| weigh) {
                Some(true) => out.framing_held += 1,
                Some(false) => out.framing_lost += 1,
                None => {}
            }
        }
        out
    }

    /// Two sessions' together.
    pub fn and(self, other: Self) -> Self {
        Self {
            steps: self.steps.and(other.steps),
            framing_held: self.framing_held.saturating_add(other.framing_held),
            framing_lost: self.framing_lost.saturating_add(other.framing_lost),
        }
    }
}

/// Why an encrypted TLS flow a pass did not open is unreadable: `no_matching_key`
/// where key material was handed in and none of it named the flow's connection,
/// `encrypted` otherwise.
///
/// `encrypted` covers, beside a flow no pass reached (no key material at all),
/// the findings that are not a key that failed to match: a flow with no
/// ClientHello to match a key by, a direction no key covered, a record that did
/// not open under keys that matched, and a record the stream no longer held.
/// Those finer findings are the flow's `decryption` cell
/// ([`DecryptionOutcome::of_tls`]); the role cells keep the coarse reason.
fn unread_reason(state: &crate::tls::TlsFlowState) -> Unstated {
    match state.outcome {
        Some(Some(crate::tls::NotDecrypted::NoKeyForSession)) => Unstated::NoMatchingKey,
        _ => Unstated::Encrypted,
    }
}

/// One flow's link, the cells that depend on whether it could be read decided
/// in ONE place.
///
/// `stream_anomalies` does not depend on that: the counters are of the
/// transport under any encryption, so an unreadable TLS flow states them.
///
/// `unread` is the reason the cells of an unreadable flow give
/// ([`unread_reason`]); it is not read for a flow that is readable. `opening`
/// is the flow's two decryption cells, which every flow states or names.
#[allow(clippy::too_many_arguments)]
fn link_of(
    flow: FlowKey,
    encryption: Encryption,
    opening: Opening,
    unread: Unstated,
    phase: SessionPhase,
    frames: u64,
    bytes: u64,
    ingest: &LinkIngest,
    sessions: SessionObservations,
    stream_anomalies: Stated<DirectedAnomalies>,
) -> Link {
    let unreadable = encryption == Encryption::EncryptedUnreadable;
    // The role cells. A zid the Inits do not give is absent for the reason that
    // fits: the flow is unreadable, or the Inits contradict each other, or the
    // message that would state it is not in the capture.
    let absent = |contradicted: bool| {
        if contradicted {
            Unstated::Mixed
        } else if unreadable {
            unread
        } else {
            Unstated::NotInCapture
        }
    };
    let (initiator, acceptor) = match ingest.roles() {
        Roles::Settled {
            initiator,
            acceptor,
        } => (
            initiator.ok_or(absent(false)),
            acceptor.ok_or(absent(false)),
        ),
        Roles::Contradicted => (Err(absent(true)), Err(absent(true))),
    };
    let pair = ingest.pair().map(|[a, b]| {
        if a <= b {
            (a.to_vec(), b.to_vec())
        } else {
            (b.to_vec(), a.to_vec())
        }
    });
    Link {
        flow,
        kind: flow.link(),
        encryption,
        decryption: opening.decryption,
        key_source: opening.key_source,
        phase: if unreadable { Err(unread) } else { Ok(phase) },
        frames: if unreadable { Err(unread) } else { Ok(frames) },
        bytes,
        first_ns: ingest.first_ns(),
        last_ns: ingest.last_ns(),
        initiator,
        acceptor,
        pair,
        versions: ingest.versions(),
        evidence: ingest.evidence(sessions),
        readings: ingest.readings(),
        stream_anomalies,
        direction_basis: DirectionBasis::Endpoints,
    }
}

/// The capture read as sessions.
///
/// One row per zid pair for the flows whose handshake named both ends, and one
/// row per flow for the rest, in the order the dissection first met each.
pub fn session_table(d: &Dissection) -> SessionTable {
    let (links, excluded) = links_of(d);
    // The session a pair stands under: the pair is UNORDERED, because the two
    // links of one session need not have been dialled by the same end.
    let mut by_pair: BTreeMap<PairKey, usize> = BTreeMap::new();
    let mut groups: Vec<(Option<PairKey>, Vec<Link>)> = Vec::new();
    for link in links {
        match link.pair.clone() {
            Some(key) => match by_pair.get(&key) {
                Some(&at) => groups[at].1.push(link),
                None => {
                    by_pair.insert(key.clone(), groups.len());
                    groups.push((Some(key), alloc::vec![link]));
                }
            },
            None => groups.push((None, alloc::vec![link])),
        }
    }
    let rows = groups
        .into_iter()
        .map(|(pair, links)| {
            let evidence = match &pair {
                Some(key) => d.row_evidence(key),
                None => links
                    .first()
                    .map(|l| l.evidence.clone())
                    .unwrap_or_default(),
            };
            SessionRow::of(links, evidence)
        })
        .collect();
    SessionTable { rows, excluded }
}
