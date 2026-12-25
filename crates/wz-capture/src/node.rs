// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y714 (§1.1f) — the capture read as NODES rather than as 5-tuples.
//!
//! # The unit this plane changes
//!
//! Every other plane in this crate observes a FLOW: a 5-tuple, or a pair of
//! endpoints on a datagram group. That is the unit the wire hands out and it is
//! the wrong unit for the question "which nodes are talking to which" — one
//! node reconnecting from a new source port is two flows, one node reached over
//! two links is two flows, and a NAT between the tap and the peer makes the
//! address a fiction while the zid stays exactly what it was.
//!
//! The zenoh identity is the ZID, and it is on the wire in three places: the
//! INIT of a unicast handshake, the JOIN a multicast peer announces itself
//! with, and the HELLO that answers a SCOUT. This plane keeps those, keyed by
//! zid, and reports what each was seen doing.
//!
//! # What counts as a LINK, and why less than you would think
//!
//! A link is recorded only where BOTH ends named themselves on one flow — an
//! INIT each way. One INIT proves a node sent one; it does not prove a session,
//! and the peer that would have answered may be outside the capture.
//!
//! R311y608's rule is enforced here rather than re-derived: a frame carrying
//! `inadmissible_on_link` is a message the LINK cannot carry, and pico's raweth
//! is exactly that case — it gives every raweth link the multicast transport,
//! whose receive path takes an INIT and does nothing with it. A JOIN on a link
//! with a handshake is the same case the other way round: a unicast receiver
//! drops it. The zid in such a message was genuinely on the wire, so it is recorded as SEEN; it never
//! establishes a link, because no session exists for it to be a link of. An
//! observer that skipped this distinction would report a topology assembled
//! from messages no participant acted on.
//!
//! # What an END is, and why a discovery message can seat one
//!
//! A link answers "which node is which end of this flow" for a flow whose two
//! ends both opened a handshake. A discovery datagram cannot make a link: a
//! SCOUT or a HELLO is one node speaking to a group or to whoever asked, and
//! the message does not name its receiver. It does name its SENDER, and the
//! capture knows which end of the flow that datagram travelled from, so the
//! census records exactly that much and no more: an
//! [`ObservedEnd`] says "this node sent a message that
//! named it, from this end of this flow".
//!
//! The receiving end is NEVER recorded. Not the multicast group, which is no
//! node, and not the asker a HELLO answers: the HELLO's destination is where
//! the capture saw it go, and the message does not say a node lives there.
//! Seating it from the address would be this plane's own stated failure, a
//! guess presented as a measurement.
//!
//! Three messages name a sender and travel on a datagram flow: a HELLO (always),
//! a SCOUT (only when its optional zid is present) and a multicast JOIN. An INIT
//! is not among them: it is half of a handshake, its ends are what
//! [`ObservedLink`] exists for, and a flow that shows
//! only one INIT has recorded no end, as it never did.
//!
//! # Producers
//!
//! Both flow tables, and after the decryption pass. `flows()` is the stream
//! half and a plane built from it alone silently omits every multicast JOIN —
//! which is where a peer census on a real deployment mostly comes from. The
//! decryption ordering is the same rule [`crate::agg`] states: a flow whose
//! plaintext was just opened carries messages, and a plane built before the
//! pass censuses the ciphertext-only view.

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::inbound::InboundFrame;
use wz_session_core::passive::{Direction, PassiveFrame};

use crate::link::{FlowEnd, FlowKey};
use crate::list_moves::ListMoves;

/// How a node came to be known.
///
/// Kept apart rather than summed because they are different strengths of
/// evidence: an INIT is a node trying to establish a session, a JOIN is a node
/// announcing itself to a group, and a HELLO is a node answering a question.
/// A census that folded them could not tell a peer that is actually talking
/// from one that merely answered a scout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NodeEvidence {
    /// INITs that named this zid, on links that can carry one.
    pub init: usize,
    /// JOINs — the multicast self-announcement.
    pub join: usize,
    /// HELLOs answering a scout — the responder naming itself.
    pub hello: usize,
    /// SCOUTs that carried a zid — the asker naming itself. Optional on the
    /// wire, so a capture full of anonymous scouts leaves this at zero without
    /// that meaning nobody scouted.
    pub scout: usize,
    /// Messages that named this zid on a link whose transport cannot act on
    /// them (R311y608). Counted, and never used to establish anything.
    pub inadmissible: usize,
}

impl NodeEvidence {
    /// Evidence a participant could have acted on.
    pub fn admissible(&self) -> usize {
        self.init + self.join + self.hello + self.scout
    }

    /// Add `other`'s counts to these, each count on its own.
    fn add(&mut self, other: &Self) {
        self.init += other.init;
        self.join += other.join;
        self.hello += other.hello;
        self.scout += other.scout;
        self.inadmissible += other.inadmissible;
    }
}

/// One zenoh node, as the wire named itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedNode {
    /// The identifier, exactly the bytes the message carried. Zenoh zids are
    /// 1..=16 bytes and shorter ones are common on pico deployments, so this is
    /// a slice and not a `[u8; 16]` — padding one would invent bytes and make
    /// two different nodes compare equal.
    pub zid: Vec<u8>,
    /// The role byte where a message carried one, in the handshake's own 2-bit
    /// packing. `None` when every message that named this node was a kind that
    /// does not state a role.
    pub whatami: Option<u8>,
    /// How it was seen.
    pub evidence: NodeEvidence,
    /// Capture anchor of the first message that named it.
    ///
    /// R311y919 (open-debt item 452) — THE NAME IS WRONG OVER A STREAM AND IS
    /// RENAMED (R2119, open-debt item 455). The value is
    /// `PassiveFrame::stream_offset`, which is a packet index on a datagram
    /// link and a BYTE OFFSET on a stream one, so under the old name
    /// `first_packet` this field reported an offset while saying packet. A
    /// wrong name is charged to every reader, and R311y919 could only put
    /// [`Self::anchors`] beside it because a rename of an emitted key was not
    /// expressible then.
    ///
    /// It is now. Item 509 gave every document its own revision and made a
    /// rename an ordinary two-step edit, so the Rust field carries the right
    /// name from here and the census document emits BOTH keys for one
    /// revision — `first_packet` announced as retiring — before the next
    /// revision drops it. See `crate::doc_revision`.
    pub first_anchor: usize,
    /// R2456 (open-debt item 701) — capture anchor of the LAST message that
    /// named it, which is what says a node STOPPED appearing.
    ///
    /// # The question [`Self::first_anchor`] alone cannot answer
    ///
    /// The consumer report that asked for this named the hole precisely: this
    /// plane is CUMULATIVE, so a node never leaves the list, and diffing two
    /// snapshots cannot report a departure either — the earlier set is always a
    /// subset of the later one. With only a first anchor, "this node is gone"
    /// is not expressible from the document at all, and the cumulative property
    /// that makes it inexpressible is one this workspace wrote down itself, in
    /// `wz_dissect_live_census`'s header.
    ///
    /// The sibling row has carried the pair since R311y918
    /// (`crate::agg::KeyexprAggregate::last_anchor`), from the same walk and one line
    /// away. Nothing had to be TRACKED to close this: this census's own
    /// `intern_scouted` already receives the anchor of every observation and,
    /// until now, used it to create the node and then dropped it.
    ///
    /// # Why `max` and not assignment
    ///
    /// A node is named on MANY flows ([`Self::flows`]), and the walk visits
    /// flows in the flow table's order rather than in anchor order — so a
    /// packet index from a later flow can be smaller than one already recorded.
    /// Plain assignment would make this the anchor of the most recently WALKED
    /// observation, which is not the same claim as the last one SEEN and would
    /// let the value move backwards. The sibling row assigns because it folds
    /// one list at a time; this plane does not have that luxury.
    pub last_anchor: usize,
    /// R2456 (open-debt item 701) — whether the pair above spans EVERY
    /// observation of this node, or only those in the space that opened it.
    ///
    /// The node edition of [`crate::agg::KeyexprAggregate::anchors_exact`], here for
    /// the same reason it is there and reached by a different route: a keyexpr
    /// row folds both directions of many flows, and a node is named on many
    /// flows too. An anchor is a coordinate in ONE space, so a node first seen
    /// on a UDP flow (a capture-global packet index) and seen again inside a
    /// TCP stream (a byte offset in that stream's direction) has two
    /// coordinates that cannot bound one interval.
    ///
    /// Reporting the pair anyway would be the failure this field's own
    /// acceptance test refuses: an interval whose ends are in different spaces
    /// spans nothing, and a consumer cannot see that from the numbers. So a
    /// foreign observation makes this `false` instead of extending the pair,
    /// and [`Self::anchors`] keeps naming the space the pair IS in.
    ///
    /// Structural, like the sibling's: always emitted, `true` on the ordinary
    /// single-space node, so a consumer never reads an absent key as "exact".
    pub anchors_exact: bool,
    /// R311y919 (open-debt item 452) — which space [`Self::first_anchor`] is
    /// in. Read this before reading that.
    ///
    /// R2456 — and [`Self::last_anchor`], when [`Self::anchors_exact`].
    pub anchors: crate::AnchorSpace,
    /// R2456 (open-debt item 701) — the space TOKEN the pair is in, which is
    /// finer than [`Self::anchors`] and is why it is not emitted.
    ///
    /// [`crate::AnchorSpace`] says how to READ an anchor; this says which
    /// coordinate system it is a number in. Two directions of two different
    /// stream lists are all `StreamBytes` and are four spaces, so the KIND
    /// cannot decide whether an observation extends the pair. The kind is what
    /// a document reports, because a reader can act on it; the token exists
    /// only to answer that question, and is `pub(crate)` for
    /// `crate::agg::KeyexprAggregate::space`'s reason.
    pub(crate) space: usize,
    /// Flows this zid was named on, in first-appearance order.
    pub flows: Vec<FlowKey>,
    /// R311y714 (§1.1f) — transport-unit bytes this node SENT, over the flows
    /// where the capture could say which end it is.
    ///
    /// Counted once per UNIT and not once per message: `unit_len` rides on
    /// every message of a batch (it is the length the message arrived under),
    /// so summing it per message multiplies a batch by its own message count.
    /// Only the message at `batch_index == 0` contributes.
    pub wire_bytes: u64,
    /// R311y714 — where this node said it can be REACHED, from the HELLO's
    /// locator list, in first-appearance order and without duplicates.
    ///
    /// The half of a node's identity that a deployment's config can be matched
    /// against: a zid answers "who" and this answers "where", and a reader
    /// holding a config file has the second and not the first. Empty for a
    /// node that only ever INITed — a locator list is a HELLO's payload, and
    /// inventing one from the flow's addresses would report the ADDRESS THIS
    /// CAPTURE SAW rather than the address the node advertises, which are
    /// different across a NAT and it is exactly the NAT case this plane exists
    /// for.
    pub locators: Vec<String>,
}

/// R2757 (open debt 790) — what a frame-level walk needs to know about the
/// MESSAGE LIST it is being handed a frame from.
///
/// # Why a type and not two more parameters
///
/// The three frame-level doors did not agree before this: `crate::agg` and
/// `crate::exchange` took a `list`, `crate::payload` did not, and all three are
/// `pub` for the live-tap consumer [`crate::agg::KeyexprSpaces`] names. Adding
/// a zid beside the `list` would have deepened that disagreement — two of the
/// three would carry two loose facts about the list and the third one fact —
/// so the facts are named together instead. A door that takes this takes the
/// same thing as the other two, which is what makes the three comparable.
///
/// # The absence is a value, not a missing argument
///
/// A live tap holding no [`NodeCensus`] builds one with
/// [`Self::unattributed`], and every record it walks answers `None` for its
/// node. That is the honest reading — a capture whose handshake nobody saw
/// carries no announced identity — and it is the same absence
/// [`crate::filter::RecordView::keyexpr`] already spells. The alternative,
/// making the parameter optional, would let a caller that simply forgot to
/// pass it look identical to a capture that genuinely had no session.
#[derive(Debug, Clone, Copy)]
pub struct ListContext<'a> {
    list: usize,
    zids: Option<&'a [alloc::vec::Vec<u8>; 2]>,
    /// The flow the list was read off and the packet the frame being walked
    /// began in, where the walk knows them: what a selector's row terms
    /// (`addr`, `port`, `link`, `packet`, ...) read.
    place: Option<(crate::link::FlowKey, Option<usize>)>,
    /// The flow's word for whether its bytes are zenoh, as the census this
    /// context came out of held it: what a selector's `zenoh` term reads. `None`
    /// where the census named none (the same absence [`Self::zids`] has).
    zenoh: Option<crate::session_table::ZenohVerdict>,
    /// The capture interface each packet of each direction of the flow was
    /// read off, `A` then `B`, as the census this context came out of held
    /// them: what a selector's `iface` term reads, by the packet of
    /// [`Self::placed`]. `None` where the census named none.
    interfaces: Option<&'a [crate::ip_facts::InterfaceRuns; 2]>,
    /// The bytes the capture holds for the transport message of the frame
    /// being walked, where the walk read them: what a selector's path terms
    /// read the `Frame` around a record from
    /// (`crate::field_path::FrameEnvelope`). `None` where the walk did not
    /// read them, and then a path through the `Frame` is undecidable.
    message: Option<&'a [u8]>,
    /// The produced-index of the frame being walked in its list, where the
    /// walk was placed: what a selector's `row` term looks the row up by.
    produced: Option<u64>,
    /// How long a message takes from the capture to each end of the flow and
    /// one back, `A` then `B`, where the flow's opening says.
    round_trips_ns: [Option<u64>; 2],
}

impl<'a> ListContext<'a> {
    /// This context, holding the bytes of the transport message of the frame
    /// being walked. A walk whose selector names no path does not read them
    /// ([`crate::filter::Filter::reads_tree`]).
    pub fn holding(self, message: Option<&'a [u8]>) -> Self {
        Self { message, ..self }
    }

    /// The bytes [`Self::holding`] gave.
    pub fn message(self) -> Option<&'a [u8]> {
        self.message
    }

    /// The list index, which is what `Dissection::message_lists` is keyed by.
    pub fn list(self) -> usize {
        self.list
    }

    /// This context, for the frame at produced-index `produced` of the list,
    /// of `flow`, whose first byte the packet `packet` carried. A walk in
    /// capture order knows all three; one that does not leaves the row terms
    /// undecidable rather than guessing.
    pub fn placed(self, flow: crate::link::FlowKey, packet: Option<usize>, produced: u64) -> Self {
        Self {
            place: Some((flow, packet)),
            produced: Some(produced),
            ..self
        }
    }

    /// The produced-index [`Self::placed`] gave, for a plane that keeps the
    /// row's place past the frame beside it.
    pub fn produced(self) -> Option<u64> {
        self.produced
    }

    /// The flow and packet [`Self::placed`] gave, for a plane that must keep
    /// them past the frame (the exchange plane judges a request at its close).
    pub fn place(self) -> Option<(crate::link::FlowKey, Option<usize>)> {
        self.place
    }

    /// The flow's word for whether its bytes are zenoh, for a plane that keeps
    /// the row's place past the frame beside it.
    pub fn zenoh(self) -> Option<crate::session_table::ZenohVerdict> {
        self.zenoh
    }

    /// The capture interface the packet [`Self::placed`] gave was read off, in
    /// the flow's `direction`, for a plane that keeps the row's place past the
    /// frame beside it. `None` for a context that was not placed at a packet,
    /// and where the census holds no interface for that packet.
    pub fn interface(
        self,
        direction: wz_session_core::passive::Direction,
    ) -> Option<crate::ip_facts::PacketInterface> {
        let packet = self.place?.1?;
        self.interfaces?[crate::agg::dir_index(direction)].at(packet as u64)
    }

    /// How long a message takes from the capture to the end that sends in
    /// `direction` and one back, where the flow's opening says: a message of
    /// that end's that follows another's sooner was sent before it heard it.
    pub fn round_trip_ns(self, direction: wz_session_core::passive::Direction) -> Option<u64> {
        self.round_trips_ns[crate::agg::dir_index(direction)]
    }

    /// The facts a selector's row terms read about a record of this list that
    /// travelled in `direction` inside the messages `messages`, or `None` for a
    /// context that was not [`Self::placed`].
    pub fn row_facts<'m>(
        self,
        messages: &'m [&'m str],
        direction: wz_session_core::passive::Direction,
    ) -> Option<crate::filter::RowFacts<'m>> {
        let (flow, packet) = self.place?;
        Some(
            crate::filter::RowFacts::of(
                messages,
                packet,
                self.produced,
                self.list,
                &flow,
                direction,
                self.zenoh,
            )
            .with_interface(self.interface(direction)),
        )
    }

    /// The zid the given direction announced, or `None` where this capture
    /// never saw the handshake that would have named it.
    pub fn zid(self, direction: wz_session_core::passive::Direction) -> Option<&'a [u8]> {
        self.zids
            .map(|z| z[crate::agg::dir_index(direction)].as_slice())
    }

    /// A list this walk can say nothing about beyond its index.
    ///
    /// For a caller with no [`SessionGrouping`] — a live tap, a replay — and
    /// NOT a fallback for one that has a grouping: see [`SessionGrouping::context`],
    /// which answers this for a list the grouping could not attribute.
    pub fn unattributed(list: usize) -> Self {
        Self {
            list,
            zids: None,
            place: None,
            zenoh: None,
            interfaces: None,
            message: None,
            produced: None,
            round_trips_ns: [None, None],
        }
    }
}

/// Two nodes that named themselves to each other on one flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedLink {
    /// Index into [`NodeCensus::nodes`] of the node on [`Direction::A`].
    pub a: usize,
    /// Index of the node on [`Direction::B`].
    pub b: usize,
    /// The flow that carried both halves.
    pub flow: FlowKey,
    /// R2457 (open-debt item 702) — the list's index in
    /// `crate::Dissection::message_lists`, which is what
    /// [`SessionGrouping`] keys by.
    ///
    /// [`Self::flow`] cannot do that job. A TCP flow and a UDP flow may carry
    /// the identical 5-tuple — `Dissection::message_lists_with_origin` says so
    /// where it explains why an origin rides beside the key — so a grouping
    /// keyed by [`FlowKey`] would hand one session's owners to the other
    /// list. The index is the same one `crate::agg` and `crate::interest`
    /// already take, from the same `enumerate()` over the same iterator, which
    /// is what makes the three walks comparable at all.
    pub list: usize,
}

/// A node seen sending from one end of a flow, where no link says who the ends
/// are.
///
/// One row per (node, end, flow), in the order the walk first met them. Two rows
/// may name the same end of one flow with different nodes (several listeners
/// can share the scouting port, so one address and port can speak for more than
/// one zid), and one node may appear at both ends of one flow (a node that
/// answers itself from a second socket). The census reports what was seen and
/// leaves the reading to the consumer, as it does for `evidence`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedEnd {
    /// Index into [`NodeCensus::nodes`] of the node that sent the message.
    pub node: usize,
    /// The end of [`Self::flow`] the message was sent from.
    pub end: FlowEnd,
    /// The flow the message travelled on.
    pub flow: FlowKey,
}

/// R2456 (open-debt item 701) — WHERE one observation sits, as the three facts
/// a node's anchor pair needs and nothing else.
///
/// A struct rather than three parameters because they travel together and are
/// meaningless apart: an anchor without its space is a number in an unstated
/// coordinate system, which is the defect `crate::AnchorSpace` was introduced to
/// end. Threading them separately through
/// [`NodeCensus::intern`] / [`NodeCensus::intern_scouted`] would also put this
/// census's second producer one argument away from passing the wrong one.
#[derive(Debug, Clone, Copy)]
struct At {
    /// The observation's anchor, in [`Self::space`].
    anchor: usize,
    /// How to READ [`Self::anchor`] — what the document reports.
    kind: crate::AnchorSpace,
    /// WHICH coordinate system [`Self::anchor`] is a number in. See
    /// [`ObservedNode::space`].
    space: usize,
}

/// A capture read as a set of nodes and the links between them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeCensus {
    /// R311y919 (open-debt item 452) — the coordinate space of the list being
    /// walked, set once per [`Self::observe_flow`].
    anchors: crate::AnchorSpace,
    /// R2456 (open-debt item 701) — which message list is being walked, set
    /// once per [`Self::observe_flow`]. Half of the space token; see
    /// [`Self::space_of`].
    ///
    /// On the census for [`Self::anchors`]' reason, and taken as an argument
    /// for `crate::interest::InterestCensus::observe_flow`'s: without it, two
    /// directions of two different stream lists are one number, and a node seen
    /// on both would have its anchor pair silently extended across a boundary
    /// the pair cannot cross.
    list: usize,
    nodes: Vec<ObservedNode>,
    links: Vec<ObservedLink>,
    /// The ends a discovery message was sent from. See [`ObservedEnd`].
    ends: Vec<ObservedEnd>,
    /// R311y714 (§1.1f) — unit bytes on a direction whose SENDER this capture
    /// cannot name.
    ///
    /// The honesty valve on every share this type computes. A capture that
    /// joins a session already in progress has no handshake, so no direction
    /// has an owner and every byte lands here — and a share of the attributed
    /// bytes alone would then be a percentage of a fraction, presented as a
    /// percentage of the whole. A reader must be able to see the denominator.
    unattributed_bytes: u64,
    /// Per message list, the word its flow's evidence gives for whether the
    /// bytes are zenoh, in [`crate::Dissection::message_lists_with_origin`]'s
    /// order: what a selector's `zenoh` term reads through
    /// [`SessionGrouping`]. Empty on a census assembled with no dissection
    /// behind it, and then every list's word is unknown.
    ///
    /// Set by [`Self::take_the_lists_facts`] when a census is handed out, and
    /// never kept by a [`NodeMemory`] across calls: a flow's word moves as its
    /// Inits arrive, and the lists a memory resumes from are what the earlier
    /// call saw.
    words: Vec<Option<crate::session_table::ZenohVerdict>>,
    /// Per message list, in the same order as [`Self::words`], the capture
    /// interface each packet of each direction of its flow was read off: what
    /// a selector's `iface` term reads through [`SessionGrouping`]. Set and
    /// dropped as the words are, for the same reason: a direction gains packets
    /// as they arrive.
    interfaces: Vec<Option<alloc::sync::Arc<[crate::ip_facts::InterfaceRuns; 2]>>>,
    /// The names the capture's interface descriptions give the interfaces
    /// [`Self::interfaces`] hold, set with them.
    interface_names: crate::filter::InterfaceNames,
    /// Per message list, in the same order, how long a message takes from the
    /// capture to each end and one back. Set and dropped as the words are.
    round_trips_ns: Vec<Option<[Option<u64>; 2]>>,
}

impl NodeCensus {
    /// An empty census.
    pub fn new() -> Self {
        Self::default()
    }

    /// The word of each message list's flow, or none for a census assembled
    /// with no dissection behind it. See the field.
    pub fn words(&self) -> &[Option<crate::session_table::ZenohVerdict>] {
        &self.words
    }

    /// The capture interface each packet of each message list's flow was read
    /// off, direction `A` then `B`, in the order of [`Self::words`]; empty
    /// for a census assembled with no dissection behind it.
    pub fn interfaces(&self) -> &[Option<alloc::sync::Arc<[crate::ip_facts::InterfaceRuns; 2]>>] {
        &self.interfaces
    }

    /// The names the capture gives its interfaces; empty for a census
    /// assembled with no dissection behind it.
    pub fn interface_names(&self) -> &crate::filter::InterfaceNames {
        &self.interface_names
    }

    /// Take from `dissection` what its flows say NOW of each of its lists: the
    /// word for whether the bytes are zenoh, and the interfaces each direction
    /// was read off, with the names the capture gives them.
    fn take_the_lists_facts(&mut self, dissection: &crate::Dissection) {
        self.words = dissection.list_zenoh_words();
        self.interfaces = dissection.list_interfaces();
        self.interface_names = crate::filter::InterfaceNames::of(dissection.described_interfaces());
        self.round_trips_ns = dissection.list_round_trips_ns();
    }

    /// Every node this capture named, in first-appearance order.
    pub fn nodes(&self) -> &[ObservedNode] {
        &self.nodes
    }

    /// Every link where both ends named themselves.
    pub fn links(&self) -> &[ObservedLink] {
        &self.links
    }

    /// Every end of a flow a message named its sender at, outside any link.
    /// See [`ObservedEnd`] for what a row claims, and for what no row claims,
    /// which is the receiving end.
    pub fn ends(&self) -> &[ObservedEnd] {
        &self.ends
    }

    /// R311y714 — unit bytes this census could not credit to any node.
    ///
    /// Read it BEFORE any share below: a capture with no handshake in it
    /// attributes nothing, and shares over an empty numerator would otherwise
    /// read as a tidy 0% rather than as "this capture cannot say".
    pub fn unattributed_bytes(&self) -> u64 {
        self.unattributed_bytes
    }

    /// Round 2016 (item 268) — WHO IS ON THIS SIDE OF THIS FLOW.
    ///
    /// The one lookup that lets the interest plane and this one meet. A
    /// declaration knows the flow it went past on and the DIRECTION that made
    /// it (`DeclaredInterest::declarer`, in the interest plane); this answers
    /// which zid that direction belongs to, and "zid a1a1a1a1 subscribes to
    /// `robot/**`" falls out of the two.
    ///
    /// ⚠ That name is NOT a doc link, and deliberately. The interest plane is
    /// behind `network-codecs`; a link to it resolves in an all-features build
    /// of this crate and is unresolved in every lean one, which is a red no
    /// per-crate doc run can show. Round 2016 shipped it as a link and Round
    /// 2017's push found it on `wz-runtime-tokio`.
    ///
    /// # `None` is a real answer and the commoner one
    ///
    /// It comes back only for a flow with a LINK — both ends named themselves,
    /// which needs the handshake to be in the capture. A tap started
    /// mid-session has no Init to read, so it has nodes it cannot place and
    /// directions it cannot own. Answering with a guess there — the flow's
    /// address, say, or the only zid seen nearby — would be this plane's own
    /// stated failure: `unattributed_bytes` exists because a share computed
    /// over an invented denominator reads as a measurement.
    ///
    /// R311y869 saw this join was one lookup away and did not make it, on the
    /// ground that the honest arm needs a fixture of its own. It has one now.
    pub fn zid_on(&self, flow: &FlowKey, dir: Direction) -> Option<&[u8]> {
        let link = self.links.iter().find(|l| &l.flow == flow)?;
        let at = match dir {
            Direction::A => link.a,
            Direction::B => link.b,
        };
        self.nodes.get(at).map(|n| n.zid.as_slice())
    }

    /// Unit bytes credited to a named node.
    pub fn attributed_bytes(&self) -> u64 {
        self.nodes.iter().map(|n| n.wire_bytes).sum()
    }

    /// R311y714 (§1.1f) — one node's share of every unit byte this capture
    /// carried, attributed or not, in parts per ten thousand.
    ///
    /// The DENOMINATOR IS THE WHOLE CAPTURE, not the attributed part. A share
    /// over the attributed bytes alone would rise as attribution got worse,
    /// which is the one direction an occupancy figure must never move.
    ///
    /// Integer basis points rather than a float: this crate is `no_std` and a
    /// percentage rendered from an integer ratio cannot drift between the two
    /// renderings that print it. TRUNCATED, so N nodes' shares sum to between
    /// `10_000 - N` and `10_000` — a consumer that needs them to add up
    /// exactly must carry the remainder itself rather than round here, where
    /// rounding would make one node's share depend on the others'.
    pub fn share_bp(&self, node: usize) -> Option<u32> {
        let total = self.attributed_bytes() + self.unattributed_bytes;
        if total == 0 {
            return None;
        }
        let n = self.nodes.get(node)?;
        Some(((n.wire_bytes.saturating_mul(10_000)) / total) as u32)
    }

    /// The node carrying `zid`, if the capture named it.
    pub fn node(&self, zid: &[u8]) -> Option<&ObservedNode> {
        self.nodes.iter().find(|n| n.zid == zid)
    }

    /// Fold one flow's decoded messages in.
    ///
    /// NO FILTER, unlike every other plane here, and the reason is a category
    /// one rather than an omission: [`crate::filter`] selects DATA-PLANE
    /// records by keyexpr, kind and payload, and a node is named by a handshake
    /// message that has none of those. Under a record selector every node would
    /// be undecidable, which is a worse answer than not offering the knob.
    ///
    /// `flow` is what makes a link answerable: two zids are peers because they
    /// named themselves on THE SAME flow in opposite directions, and a fold
    /// that took only the frames could not say that.
    pub fn observe_flow(
        &mut self,
        flow: &FlowKey,
        frames: crate::messages::Messages<'_>,
        // R2456 (open-debt item 701) — the list's index in
        // `Dissection::message_lists()`, which `crate::agg` and
        // `crate::interest` already take for the same reason: it is half the
        // space token, and without it two directions of two different flows are
        // one number.
        list: usize,
    ) {
        let (mut ends, mut bytes) = ([None, None], [0, 0]);
        self.fold_list_from(flow, frames, list, 0, &mut ends, &mut bytes);
        self.settle_list(flow, ends, bytes);
    }

    /// The first pass of [`Self::observe_flow`] over the list's messages from
    /// `start` on: each node a message names interned and its evidence counted,
    /// a JOIN's sender seated, and in `ends` the node each direction's latest
    /// admissible INIT named. Each direction's unit bytes from `start` on are
    /// added to `bytes`, which [`Self::settle_list`] credits once the list's
    /// ends are known.
    ///
    /// Taken from `start` with the ends and bytes an earlier call left, it is the
    /// pass over the whole list: nothing it does to a message depends on a
    /// message after it, which is why the crediting waits for the settle.
    fn fold_list_from(
        &mut self,
        flow: &FlowKey,
        frames: crate::messages::Messages<'_>,
        list: usize,
        start: usize,
        ends: &mut [Option<usize>; 2],
        bytes: &mut [u64; 2],
    ) {
        // R2206 (open-debt item 561) — the space is read off the frames rather
        // than handed in. It arrived as an argument decided one layer up by a
        // match over the message lists, and that second opinion was item 561.
        // The first frame answers for the list: every frame of one list comes
        // out of the same producer, and `the_space_a_list_reports_is_the_one_\
        // its_frames_carry` is what holds that.
        if let Some(head) = frames.heads_from(0).next() {
            self.anchors = crate::AnchorSpace::from(head.offset_space);
        }
        self.list = list;
        // Per-direction, the last zid seen naming itself on an admissible
        // message. A flow that re-handshakes names the same pair again, and a
        // flow that is genuinely reused by a different node names the new one —
        // taking the latest is what keeps the link current rather than
        // remembering a node that has gone.
        //
        // Only an Init or a Join names a node, and a message's head says which
        // it is, so no other message is decoded (open-debt item 924).
        for (at, head) in frames.heads_from(start).enumerate() {
            if !may_name_a_zid(head.kind) {
                continue;
            }
            // `heads_from` yields only the places the list holds, so a place it names has a row.
            let Some(row) = frames.get(start + at) else {
                continue;
            };
            let frame: &PassiveFrame = &row;
            let Some((zid, whatami, kind)) = named_zid(frame) else {
                continue;
            };
            if zid.is_empty() {
                // A zid field that decoded to nothing names no node. Skipped
                // rather than recorded as a node with an empty identity, which
                // would alias every such message onto one fictional peer.
                continue;
            }
            let idx = self.intern(&zid, whatami, frame, flow);
            if frame.inadmissible_on_link {
                self.nodes[idx].evidence.inadmissible += 1;
                // NOT an end of any link: see the module docs.
                continue;
            }
            match kind {
                Named::Init => self.nodes[idx].evidence.init += 1,
                Named::Join => self.nodes[idx].evidence.join += 1,
                Named::Hello => self.nodes[idx].evidence.hello += 1,
                Named::Scout => self.nodes[idx].evidence.scout += 1,
            }
            // Only a UNICAST handshake makes a node an end of a link. A JOIN is
            // an announcement to a group and its "other end" is every listener,
            // which is not a pair and must not be reported as one.
            if matches!(kind, Named::Init) {
                ends[dir_index(frame.direction)] = Some(idx);
            }
            // The announcement still names its SENDER, and the direction it
            // travelled says which end of the flow that is. The listeners are
            // not named by it and are not seated: see the module docs.
            if matches!(kind, Named::Join) {
                self.record_end(idx, end_sending(frame.direction), flow);
            }
        }
        // Read off the heads: the unit's length and direction are all it needs,
        // and once per unit (see `ObservedNode::wire_bytes`).
        for frame in frames.heads_from(start) {
            if frame.batch_index == 0 {
                bytes[dir_index(frame.direction)] += frame.unit_len as u64;
            }
        }
    }

    /// The end of [`Self::observe_flow`] for the list it last folded: the link
    /// between the two ends `ends` settled, and each direction's `bytes`
    /// credited to the node at its end or said to be nobody's.
    ///
    /// R311y714 (§1.1f) — after the whole list, and it has to be: which node
    /// owns a direction is settled by the handshake, and a fold that attributed
    /// bytes as it walked would credit everything before the INIT to nobody
    /// even on a flow whose INIT arrives one message later.
    fn settle_list(&mut self, flow: &FlowKey, ends: [Option<usize>; 2], bytes: [u64; 2]) {
        if let (Some(a), Some(b)) = (ends[0], ends[1]) {
            if a != b {
                self.record_link(a, b, flow);
            }
        }
        for (end, bytes) in ends.into_iter().zip(bytes) {
            match end {
                Some(idx) => self.nodes[idx].wire_bytes += bytes,
                None => self.unattributed_bytes += bytes,
            }
        }
    }

    /// Take the census one list's [`ListPart`] holds into this one, as folding
    /// that list after the lists before it would have: its nodes interned by
    /// zid in the order the list named them, their evidence, anchors and flows
    /// joined to what earlier lists said of the same zid, its JOIN seats, its
    /// link and its bytes credited by the ends the whole list settled.
    fn absorb_list(&mut self, part: &ListPart) {
        if part.headed {
            self.anchors = part.census.anchors;
        }
        self.list = part.list;
        let here: Vec<usize> = part
            .census
            .nodes
            .iter()
            .map(|node| self.absorb_node(node))
            .collect();
        for end in &part.census.ends {
            self.record_end(here[end.node], end.end, &end.flow);
        }
        let ends = part.ends.map(|end| end.map(|at| here[at]));
        self.settle_list(&part.flow, ends, part.bytes);
    }

    /// Take `node`, as a census of one later list numbered it, into this
    /// census, and return its index here: what interning each message of that
    /// list that named it would have done.
    ///
    /// Its anchors join this census's only where they are in the space this
    /// census opened the node in. A list's spaces are its own (a stream
    /// direction's) or the packet space every packet-anchored list shares, so
    /// a node's anchors in a later list extend its interval only through the
    /// packet space, and otherwise make it partial, as each message would.
    fn absorb_node(&mut self, node: &ObservedNode) -> usize {
        let Some(idx) = self.nodes.iter().position(|n| n.zid == node.zid) else {
            self.nodes.push(node.clone());
            return self.nodes.len() - 1;
        };
        let held = &mut self.nodes[idx];
        if held.space == node.space {
            held.last_anchor = held.last_anchor.max(node.last_anchor);
            held.anchors_exact &= node.anchors_exact;
        } else {
            held.anchors_exact = false;
        }
        if held.whatami.is_none() {
            held.whatami = node.whatami;
        }
        held.evidence.add(&node.evidence);
        for flow in &node.flows {
            if !held.flows.contains(flow) {
                held.flows.push(*flow);
            }
        }
        held.wire_bytes += node.wire_bytes;
        idx
    }

    /// R311y714 — fold one datagram flow's SCOUTING list in.
    ///
    /// A THIRD row producer, and the compiler is what found it: the `Hello`
    /// evidence kind was unconstructible because a HELLO never enters
    /// `frames` — a scouting message advances no session, so
    /// [`crate::DatagramDissection`] keeps it in its own list. A census built
    /// from `frames` alone reports zero nodes on a capture whose whole content
    /// is discovery, which is exactly what a first look at a deployment is.
    ///
    /// No link is recorded here. A HELLO names its sender and a SCOUT names its
    /// asker, and neither states that a session was established — the INIT
    /// that would is on a different flow. What each DOES establish is which end
    /// of its own flow the sender sat at, and that is recorded as an
    /// [`ObservedEnd`]: a SCOUT only when it carries the optional zid, because
    /// an asker that declined to be named has no node to seat.
    ///
    /// # R2456 (open-debt item 701) — this producer names its own space
    ///
    /// A [`crate::ScoutingDatagram`]'s anchor is a `packet_index`, so this list
    /// is always [`crate::AnchorSpace::PacketIndex`] and there is nothing to
    /// read off a frame, because there are no frames here.
    ///
    /// It used to take the space from this census's own `anchors` field, which
    /// [`Self::observe_flow`] sets and this method never did — so a node first
    /// named by a HELLO inherited the space of whichever message list the walk
    /// happened to finish on, and on a capture whose last list was a stream it
    /// reported a capture-global packet index under `"offset_space":"stream"`.
    /// Harmless while the document emitted one anchor per node and nothing
    /// compared two; not harmless once [`ObservedNode::last_anchor`] joined it,
    /// because a leaked space is exactly what
    /// [`ObservedNode::anchors_exact`] exists to notice, and a token that is
    /// itself a leak would have made the flag agree with anything.
    pub fn observe_scouting(&mut self, flow: &FlowKey, scouting: crate::Scoutings<'_>) {
        ScoutingFold::over(*flow, scouting).apply_to(self);
    }

    fn record_link(&mut self, a: usize, b: usize, flow: &FlowKey) {
        // R2457 — the LIST as well, read off `self.list` which
        // `observe_flow` set for this walk. Two lists carrying the same flow
        // key are two links, and deduping without it would drop the second.
        let list = self.list;
        let already = self
            .links
            .iter()
            .any(|l| l.a == a && l.b == b && &l.flow == flow && l.list == list);
        if !already {
            self.links.push(ObservedLink {
                a,
                b,
                flow: *flow,
                list,
            });
        }
    }

    /// Seat `node` at `end` of `flow`, once.
    ///
    /// Deduplicated on the whole triple: a node that scouts every second is one
    /// row, and the same node at the other end of the same flow is another.
    fn record_end(&mut self, node: usize, end: FlowEnd, flow: &FlowKey) {
        let already = self
            .ends
            .iter()
            .any(|e| e.node == node && e.end == end && &e.flow == flow);
        if !already {
            self.ends.push(ObservedEnd {
                node,
                end,
                flow: *flow,
            });
        }
    }

    /// R2456 (open-debt item 701) — the space token an observation is in.
    ///
    /// `crate::agg::ThroughputTable::observe_flow_where`'s composition, spelled
    /// the same way for the same reason: every
    /// [`crate::AnchorSpace::PacketIndex`] list shares one token because a
    /// packet index is global to the capture, while a byte offset is absolute
    /// only within its own list and its own direction.
    ///
    /// The KIND is a parameter rather than [`Self::anchors`] because this
    /// census has a second producer. [`Self::observe_scouting`] folds a list
    /// that carries no [`PassiveFrame`], so `self.anchors` is whatever the last
    /// [`Self::observe_flow`] left there — see that method for what reading it
    /// would have claimed.
    fn space_of(&self, anchors: crate::AnchorSpace, dir: Direction) -> usize {
        match anchors {
            crate::AnchorSpace::PacketIndex => 0,
            crate::AnchorSpace::StreamBytes => 1 + self.list * 2 + dir_index(dir),
        }
    }

    /// Name the lists this census names by where `moves` says they stand now.
    /// The facts per list ([`Self::take_the_lists_facts`]) are not renamed: a
    /// census that is kept holds none.
    fn relist(&mut self, moves: &ListMoves) {
        let Self {
            anchors: _,
            list,
            nodes,
            links,
            ends: _,
            unattributed_bytes: _,
            words: _,
            interfaces: _,
            interface_names: _,
            round_trips_ns: _,
        } = self;
        *list = moves.list(*list);
        for node in nodes {
            node.space = moves.anchor_space(node.space);
        }
        for link in links {
            link.list = moves.list(link.list);
        }
    }

    fn intern(
        &mut self,
        zid: &[u8],
        whatami: Option<u8>,
        frame: &PassiveFrame,
        flow: &FlowKey,
    ) -> usize {
        let at = At {
            anchor: frame.stream_offset,
            kind: self.anchors,
            space: self.space_of(self.anchors, frame.direction),
        };
        self.intern_scouted(zid, whatami, at, flow)
    }

    fn intern_scouted(&mut self, zid: &[u8], whatami: Option<u8>, at: At, flow: &FlowKey) -> usize {
        let idx = match self.nodes.iter().position(|n| n.zid == zid) {
            Some(i) => i,
            None => {
                self.nodes.push(ObservedNode {
                    zid: zid.to_vec(),
                    whatami,
                    evidence: NodeEvidence::default(),
                    first_anchor: at.anchor,
                    last_anchor: at.anchor,
                    anchors_exact: true,
                    anchors: at.kind,
                    space: at.space,
                    flows: Vec::new(),
                    wire_bytes: 0,
                    locators: Vec::new(),
                });
                self.nodes.len() - 1
            }
        };
        let node = &mut self.nodes[idx];
        // R2456 (open-debt item 701) — the pair belongs to the space that
        // OPENED it, which is `crate::agg::ThroughputTable::observe_flow_where`'s
        // rule and is here for the reason `ObservedNode::anchors_exact` states.
        // An observation from another space cannot extend an interval it is not
        // in; what it does instead is make the interval partial, which the node
        // SAYS rather than absorbing the number and reporting a span that spans
        // nothing.
        if node.space == at.space {
            // `max`, not assignment — see `ObservedNode::last_anchor`.
            node.last_anchor = node.last_anchor.max(at.anchor);
        } else {
            node.anchors_exact = false;
        }
        // FIRST role wins. A later message disagreeing about a node's role is a
        // finding, not a correction, and overwriting would hide it; the census
        // keeps what it first saw and the disagreement remains visible as two
        // messages with different roles in the capture.
        if node.whatami.is_none() {
            node.whatami = whatami;
        }
        if !node.flows.contains(flow) {
            node.flows.push(*flow);
        }
        idx
    }
}

/// The produced-index of the oldest message a scouting list holds.
fn first_produced(scouting: &crate::Scoutings<'_>) -> u64 {
    scouting.produced() - scouting.len() as u64
}

/// What one datagram flow's scouting list named, folded once: the nodes its
/// messages named, in the order the list first named them, with what it said of
/// each, and the ends it seated them at, in the order it first seated them.
///
/// Applying it to a census ([`Self::apply_to`]) leaves the census as folding the
/// list's messages into it one by one leaves it, whatever the census held
/// before: a node's interval runs from the first anchor to the greatest, its
/// role is the first one stated, its locators and the ends keep their first
/// appearance, and its evidence adds up. So a memory goes on with it as the list
/// grows, applies it to every call's census, and reads each message once.
#[derive(Debug, Clone)]
struct ScoutingFold {
    flow: FlowKey,
    /// The produced-index of the oldest message taken, and one past the newest.
    first_produced: u64,
    produced: u64,
    nodes: Vec<ScoutedNode>,
    /// Each end a node was seated at, by its place in `nodes`, once.
    ends: Vec<(usize, FlowEnd)>,
}

/// One node a scouting list named, as [`ScoutingFold`] keeps it.
#[derive(Debug, Clone)]
struct ScoutedNode {
    zid: Vec<u8>,
    /// The first role a message stated for it.
    whatami: Option<u8>,
    first_anchor: usize,
    last_anchor: usize,
    locators: Vec<String>,
    hello: usize,
    scout: usize,
}

impl ScoutingFold {
    /// A fold that has taken nothing, of a list whose oldest message held has
    /// produced-index `first_produced`.
    fn new(flow: FlowKey, first_produced: u64) -> Self {
        Self {
            flow,
            first_produced,
            produced: first_produced,
            nodes: Vec::new(),
            ends: Vec::new(),
        }
    }

    /// The fold of every message `scouting` holds.
    fn over(flow: FlowKey, scouting: crate::Scoutings<'_>) -> Self {
        let mut fold = Self::new(flow, first_produced(&scouting));
        fold.take_new(scouting);
        fold
    }

    /// Whether this fold may go on with `scouting`, the list of `flow` now: the
    /// same flow, nothing trimmed from its front since, nothing fewer produced.
    fn continues(&self, flow: &FlowKey, scouting: &crate::Scoutings<'_>) -> bool {
        self.flow == *flow
            && self.first_produced == first_produced(scouting)
            && self.produced <= scouting.produced()
    }

    /// Take the messages of `scouting` this fold has not taken, and return how
    /// many were read.
    fn take_new(&mut self, scouting: crate::Scoutings<'_>) -> u64 {
        let from = usize::try_from(self.produced - first_produced(&scouting)).unwrap_or(usize::MAX);
        let mut read = 0;
        // By position and not by skipping an iterator: each message is decoded
        // when it is reached, and a skipped one would be decoded too.
        for index in from..scouting.len() {
            if let Some(datagram) = scouting.get(index) {
                self.take(&datagram);
                read += 1;
            }
        }
        self.produced = scouting.produced();
        read
    }

    /// Take one message. See [`NodeCensus::observe_scouting`] for what each
    /// kind says of its sender.
    fn take(&mut self, datagram: &crate::ScoutingDatagram) {
        let Ok(decoded) = &datagram.frame else {
            return;
        };
        // A datagram that holds more than the message read out of it names
        // nobody, on `named_zid`'s rule for a transport unit.
        if !datagram.read_whole {
            return;
        }
        let (zid, whatami, kind) = match decoded {
            wz_session_core::scouting_message::ScoutingFrame::Hello { body, .. } => {
                (body.zid.to_vec(), Some(body.whatami()), Named::Hello)
            }
            // The zid is OPTIONAL on a scout: a node may ask without saying
            // who it is, and `None` is that node declining to be named
            // rather than an empty identity.
            wz_session_core::scouting_message::ScoutingFrame::Scout { body, .. } => {
                match body.zid.as_option() {
                    Some(z) => (z.to_vec(), None, Named::Scout),
                    None => return,
                }
            }
            _ => return,
        };
        if zid.is_empty() {
            return;
        }
        let node = match self.nodes.iter().position(|n| n.zid == zid) {
            Some(i) => i,
            None => {
                self.nodes.push(ScoutedNode {
                    zid,
                    whatami: None,
                    first_anchor: datagram.packet_index,
                    last_anchor: datagram.packet_index,
                    locators: Vec::new(),
                    hello: 0,
                    scout: 0,
                });
                self.nodes.len() - 1
            }
        };
        // The message names its sender, and the datagram says which end of the
        // flow it travelled from. The receiver is not named by either message
        // and is not seated: see the module docs.
        let end = end_sending(datagram.direction);
        if !self.ends.contains(&(node, end)) {
            self.ends.push((node, end));
        }
        let scouted = &mut self.nodes[node];
        scouted.last_anchor = scouted.last_anchor.max(datagram.packet_index);
        if scouted.whatami.is_none() {
            scouted.whatami = whatami;
        }
        // R311y714 — the locator list, which only a HELLO carries. Taken from
        // the decoded body rather than from the flow's addresses: see
        // `ObservedNode::locators` for why the two are not the same claim.
        if let wz_session_core::scouting_message::ScoutingFrame::Hello { body, .. } = decoded {
            if let Some(list) = body.locators.as_option() {
                for loc in list.iter() {
                    let text = loc.locator.as_str();
                    if !text.is_empty() && !scouted.locators.iter().any(|l| l == text) {
                        scouted.locators.push(String::from(text));
                    }
                }
            }
        }
        match kind {
            Named::Hello => scouted.hello += 1,
            Named::Scout => scouted.scout += 1,
            _ => {}
        }
    }

    /// Fold what this list named into `census`, as its messages one by one would.
    fn apply_to(&self, census: &mut NodeCensus) {
        // R2456 — PacketIndex by construction, not by inheritance. See
        // `NodeCensus::observe_scouting`.
        let space = census.space_of(crate::AnchorSpace::PacketIndex, Direction::A);
        let mut at_census = Vec::with_capacity(self.nodes.len());
        for scouted in &self.nodes {
            let at = At {
                anchor: scouted.first_anchor,
                kind: crate::AnchorSpace::PacketIndex,
                space,
            };
            let idx = census.intern_scouted(&scouted.zid, scouted.whatami, at, &self.flow);
            let node = &mut census.nodes[idx];
            if node.space == space {
                node.last_anchor = node.last_anchor.max(scouted.last_anchor);
            } else {
                node.anchors_exact = false;
            }
            for text in &scouted.locators {
                if !node.locators.contains(text) {
                    node.locators.push(text.clone());
                }
            }
            node.evidence.hello += scouted.hello;
            node.evidence.scout += scouted.scout;
            at_census.push(idx);
        }
        for &(node, end) in &self.ends {
            census.record_end(at_census[node], end, &self.flow);
        }
    }
}

/// Which kind of message named a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Init,
    Join,
    Hello,
    Scout,
}

fn dir_index(d: Direction) -> usize {
    match d {
        Direction::A => 0,
        Direction::B => 1,
    }
}

/// The end of a flow a message of `d` is sent FROM. Direction `a` is the half
/// sent from the low endpoint, so its sender is the low end.
fn end_sending(d: Direction) -> FlowEnd {
    FlowEnd::sending(matches!(d, Direction::A))
}

/// The zid a transport message names, if it names one.
///
/// The handshake `cbyte` packs the zid length minus one in its top nibble and
/// the 2-bit role in its LOW two bits; the decoded body already carries the zid
/// as bytes, so the length is not re-derived here — reading it twice is how the
/// two spellings drift. The role is read through the body's own `whatami()`
/// accessor, the one place the codec's bit layout is written, and not through a
/// mask of this module's: a private `(cbyte >> 1) & 0x03` here read a peer as a
/// router and a client as a peer until the sweep in
/// `the_role_a_handshake_names_is_the_role_the_census_states` was written.
///
/// Only out of a framing unit read whole (`PassiveFrame::unit_read_whole`): an
/// Init that opens a unit of arbitrary bytes decodes often enough to name a node
/// nobody runs, and is not followed by messages that end where the unit ends.
fn named_zid(frame: &PassiveFrame) -> Option<(Vec<u8>, Option<u8>, Named)> {
    let Ok(decoded) = &frame.frame else {
        return None;
    };
    if !frame.unit_read_whole {
        return None;
    }
    match decoded {
        InboundFrame::Init { body, .. } => {
            Some((body.zid.to_vec(), Some(body.whatami()), Named::Init))
        }
        InboundFrame::Join { body, .. } => {
            Some((body.zid.to_vec(), Some(body.whatami()), Named::Join))
        }
        _ => None,
    }
}

/// R311y714 — the whole capture, read as nodes.
///
/// BOTH flow tables, for the reason stated in the module docs and measured four
/// times before it was written down: `flows()` is the stream half, and a peer
/// census that skipped `datagram_flows()` would miss every multicast JOIN.
pub fn nodes(dissection: &crate::Dissection) -> NodeCensus {
    let mut census = NodeCensus::new();
    // R311y721 — every list, through the dissection's own enumeration. A
    // `quic/...` peer's Init is inside a QUIC stream and a serial peer's is
    // inside a COBS frame; a census that named the two flow tables would report
    // either deployment as having no participants at all.
    // R2456 (open-debt item 701) — `enumerate()`'s index, not a number of this
    // walk's own: it is half the space token, and two lists handed the same one
    // would make two coordinate systems look like one. See
    // `NodeCensus::space_of`.
    for (list, (flow, frames)) in dissection.message_lists().enumerate() {
        census.observe_flow(&flow, frames, list);
    }
    for flow in dissection.datagram_flows() {
        // The scouting list, which is where a discovery-only capture's nodes
        // all are. A SECOND producer and not a frame list: a scouting datagram
        // is in the Scout/Hello namespace rather than the transport one, so it
        // cannot be a `PassiveFrame` and `message_lists` cannot carry it.
        census.observe_scouting(&flow.flow, flow.scouting());
    }
    census.take_the_lists_facts(dissection);
    census
}

/// Whether a message of `kind` (a row head's [`InboundFrame::kind_code`]) can
/// name a node: what [`named_zid`] asks first, answered
/// without decoding the message.
fn may_name_a_zid(kind: u8) -> bool {
    kind == InboundFrame::KIND_INIT || kind == InboundFrame::KIND_JOIN
}

/// What a [`NodeMemory`] has done: messages it took, folds it continued and folds
/// it began again. What a test reads instead of a clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NodeStats {
    /// Messages fed to the census, over every list.
    pub messages_folded: u64,
    /// Calls that began from the first message.
    pub restarts: u64,
    /// Calls that continued from where the last one stopped.
    pub resumes: u64,
    /// Scouting messages read, over every datagram flow: each once as its list
    /// grows, and again only when its list was trimmed at its front.
    pub scouting_folded: u64,
}

/// What a node census kept of ONE message list, folded on its own: the nodes
/// the list named, numbered in the order it named them, with their evidence,
/// anchors and JOIN seats, the two ends its INITs settled so far, and each
/// direction's unit bytes not yet credited to anyone.
///
/// # Why per list
///
/// The census of a capture numbers its nodes in the order the lists named them,
/// credits a direction's bytes to the node its LAST handshake named, and links
/// the two ends a list settled by its end. A census kept whole could take a
/// message that names a node only by folding again: the bytes it credited
/// before the handshake, a node a later handshake on an earlier list must come
/// before, and the link of a list that re-handshook all move. Kept per list,
/// each of those is settled when the lists are joined
/// ([`NodeCensus::absorb_list`]), in list order and by each list's ends as
/// they stand, which costs the nodes and not the messages, so a handshake costs
/// what arrived with it.
#[derive(Debug, Clone)]
struct ListPart {
    flow: FlowKey,
    /// The list's index among `Dissection::message_lists`, which its stream
    /// anchors' space and its link are named by.
    list: usize,
    /// The list's nodes and JOIN seats, as a census of it alone holds them.
    census: NodeCensus,
    ends: [Option<usize>; 2],
    bytes: [u64; 2],
    /// The list held a message at its last fold, so its anchors' space is the
    /// census's when the lists are joined.
    headed: bool,
}

impl ListPart {
    /// A part of the list `list` of `flow` that has folded nothing.
    fn new(flow: FlowKey, list: usize) -> Self {
        Self {
            flow,
            list,
            census: NodeCensus::new(),
            ends: [None, None],
            bytes: [0, 0],
            headed: false,
        }
    }

    /// This part, its list standing at `list` now: `moves` says so of every
    /// list, and what the part keeps by the old place it names by the new one.
    fn relisted(mut self, list: usize, moves: &ListMoves) -> Self {
        self.list = list;
        self.census.relist(moves);
        self
    }

    /// Fold the list's messages from `start` on.
    fn take(&mut self, frames: crate::messages::Messages<'_>, start: usize) {
        self.headed = frames.heads_from(0).next().is_some();
        self.census.fold_list_from(
            &self.flow,
            frames,
            self.list,
            start,
            &mut self.ends,
            &mut self.bytes,
        );
    }
}

/// The lists a node census stopped at, and what it kept of each.
#[derive(Debug)]
struct NodeSaved {
    /// One part per message list, in the dissection's order. Scouting is folded
    /// over a COPY of their joined census, so it never has to be undone.
    parts: Vec<ListPart>,
    lists: Vec<crate::ListMark>,
    /// Messages folded since the census began: more than the lists hold says
    /// it went on across a front trim and holds history.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    folded: u64,
}

/// The node census of a capture, kept between calls so that a call after a few
/// more packets folds those packets and not the capture.
///
/// # When it continues
///
/// When the capture it stopped in is still a PREFIX of the capture now (the same
/// lists, nothing trimmed from a list's front: see
/// `Dissection::capture_order_since`). A message that names a node is folded
/// like any other: each list is kept apart (`ListPart`) and the lists are
/// joined at every call, so the bytes a direction carried before its handshake
/// are credited to the node it names, and a node a late handshake names on an
/// earlier list is numbered before the nodes later lists named, without folding
/// a message again. A list whose place among the lists moved goes on at its new
/// one.
///
/// Each datagram flow's scouting list is folded once, as it grows, into what it
/// named, and that is applied to a copy of the census at every call: a node first
/// named by a HELLO is interned after every node the transport named, an order a
/// fold of the scouting lists into the saved census could not keep. A list
/// trimmed at its front is folded again over what it holds, as the census of what
/// is held reads it.
///
/// The result is the census [`nodes`] builds for the same capture, and a test
/// holds the two equal at every step of a growing one.
#[derive(Debug, Default)]
pub struct NodeMemory {
    saved: Option<NodeSaved>,
    stats: NodeStats,
    /// One fold per datagram flow, in the dissection's order.
    scouting: Vec<ScoutingFold>,
}

impl NodeMemory {
    /// A memory that has folded nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// The work this memory has done since it was made.
    pub fn stats(&self) -> NodeStats {
        self.stats
    }

    /// Let go of what was folded, so the next call begins again over what the
    /// lists hold: what a census over its history asks when its planes began
    /// again there, so the node plane covers the same messages they do.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn begin_again(&mut self) {
        self.saved = None;
    }

    /// Whether every message this census has folded is still held by the lists
    /// of `dissection`: then it is the census of what is held, and beginning it
    /// again over them would fold the same messages to the same census.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn covers_only_what_is_held(&self, dissection: &crate::Dissection) -> bool {
        let held: u64 = dissection
            .message_lists_with_origin()
            .map(|(_, _, frames)| frames.len() as u64)
            .sum();
        match &self.saved {
            Some(saved) => saved.folded <= held,
            None => true,
        }
    }

    /// The node census of `dissection`, continuing the last one when it may.
    pub fn nodes(&mut self, dissection: &crate::Dissection) -> NodeCensus {
        self.nodes_with(dissection, crate::TrimPolicy::Restart)
    }

    /// [`Self::nodes`] for a reader that keeps the HISTORY of what it has folded:
    /// the census goes on across a front trim instead of beginning again, so it
    /// still names a node whose handshake a ceiling has since taken, and a call
    /// after a trim folds the messages that arrived and not the whole capture. It
    /// differs from the census of the messages held NOW in whatever the trimmed
    /// ones contributed (a node only they named, the bytes only they carried);
    /// see [`crate::TrimPolicy`] for who may ask for it.
    #[cfg(feature = "dissect")]
    pub(crate) fn nodes_across_trims(&mut self, dissection: &crate::Dissection) -> NodeCensus {
        self.nodes_with(dissection, crate::TrimPolicy::Continue)
    }

    fn nodes_with(
        &mut self,
        dissection: &crate::Dissection,
        trims: crate::TrimPolicy,
    ) -> NodeCensus {
        let current: Vec<(
            FlowKey,
            crate::MessageListOrigin,
            wz_session_core::passive_messages::Messages<'_>,
        )> = dissection.message_lists_with_origin().collect();
        if !self.resume(&current, trims) {
            self.restart(&current);
        }
        let mut census = NodeCensus::new();
        for part in &self.saved.as_ref().expect("a census was kept above").parts {
            census.absorb_list(part);
        }
        self.fold_scouting(dissection);
        for fold in &self.scouting {
            fold.apply_to(&mut census);
        }
        // On the COPY, like the scouting above: the saved census holds what the
        // lists said, and the words and interfaces are what the flows say now.
        census.take_the_lists_facts(dissection);
        census
    }

    /// Bring the scouting folds up to `dissection`'s datagram flows: each goes on
    /// with the messages its list produced since the last call, and is folded
    /// again over what the list holds when the list was trimmed at its front.
    fn fold_scouting(&mut self, dissection: &crate::Dissection) {
        let flows = dissection.datagram_flows();
        self.scouting.truncate(flows.len());
        for (i, flow) in flows.iter().enumerate() {
            let scouting = flow.scouting();
            let continues = self
                .scouting
                .get(i)
                .is_some_and(|fold| fold.continues(&flow.flow, &scouting));
            if continues {
                self.stats.scouting_folded += self.scouting[i].take_new(scouting);
                continue;
            }
            let mut fold = ScoutingFold::new(flow.flow, first_produced(&scouting));
            self.stats.scouting_folded += fold.take_new(scouting);
            if i < self.scouting.len() {
                self.scouting[i] = fold;
            } else {
                self.scouting.push(fold);
            }
        }
    }

    fn restart(
        &mut self,
        current: &[(
            FlowKey,
            crate::MessageListOrigin,
            wz_session_core::passive_messages::Messages<'_>,
        )],
    ) {
        let mut parts = Vec::with_capacity(current.len());
        let mut lists = Vec::with_capacity(current.len());
        for (list, (flow, origin, frames)) in current.iter().enumerate() {
            let mut part = ListPart::new(*flow, list);
            part.take(*frames, 0);
            self.stats.messages_folded += frames.len() as u64;
            lists.push(crate::ListMark {
                flow: *flow,
                origin: *origin,
                first_produced: frames.produced() - frames.len() as u64,
                produced: frames.produced(),
                last_packet: 0,
                also: Vec::new(),
            });
            parts.push(part);
        }
        self.saved = Some(NodeSaved {
            parts,
            lists,
            #[cfg(all(feature = "dissect", feature = "network-codecs"))]
            folded: current
                .iter()
                .map(|(_, _, frames)| frames.len() as u64)
                .sum(),
        });
        self.stats.restarts += 1;
    }

    /// Continue from the last call if the capture still allows it. Nothing is
    /// touched until every condition has held, so a `false` leaves the memory as
    /// it was for [`Self::restart`] to replace.
    fn resume(
        &mut self,
        current: &[(
            FlowKey,
            crate::MessageListOrigin,
            wz_session_core::passive_messages::Messages<'_>,
        )],
        trims: crate::TrimPolicy,
    ) -> bool {
        let Some(saved) = self.saved.as_mut() else {
            return false;
        };
        let Some(continues) = crate::list_continuations(current, Some(&saved.lists)) else {
            return false;
        };
        for (list, (flow, origin, frames)) in current.iter().enumerate() {
            let Some(at) = continues[list] else {
                continue;
            };
            let mark = &saved.lists[at];
            let first = frames.produced() - frames.len() as u64;
            // An EARLIER first message than the mark saw is another list standing
            // where the mark's was, whatever the policy says of a trim.
            if mark.flow != *flow
                || mark.origin != *origin
                || first < mark.first_produced
                || (trims == crate::TrimPolicy::Restart && mark.first_produced != first)
                || mark.produced > frames.produced()
            {
                return false;
            }
        }
        let moves = ListMoves::of(&continues, saved.lists.len());
        let mut parts = Vec::with_capacity(current.len());
        let mut lists = Vec::with_capacity(current.len());
        for (list, (flow, origin, frames)) in current.iter().enumerate() {
            let fresh = ListPart::new(*flow, list);
            let (start, mut part) = match continues[list] {
                Some(at) => {
                    let first = frames.produced() - frames.len() as u64;
                    let part = core::mem::replace(&mut saved.parts[at], fresh);
                    (
                        (saved.lists[at].produced.max(first) - first) as usize,
                        // Its anchors' space and its link are named by its place.
                        if at == list {
                            part
                        } else {
                            part.relisted(list, &moves)
                        },
                    )
                }
                None => (0, fresh),
            };
            if start < frames.len() {
                part.take(*frames, start);
                self.stats.messages_folded += (frames.len() - start) as u64;
                #[cfg(all(feature = "dissect", feature = "network-codecs"))]
                {
                    saved.folded += (frames.len() - start) as u64;
                }
            }
            lists.push(crate::ListMark {
                flow: *flow,
                origin: *origin,
                first_produced: frames.produced() - frames.len() as u64,
                produced: frames.produced(),
                last_packet: 0,
                also: Vec::new(),
            });
            parts.push(part);
        }
        saved.lists = lists;
        saved.parts = parts;
        self.stats.resumes += 1;
        true
    }
}

/// R2457 (open-debt item 702) — which SESSION each message list belongs to, and
/// which side of it each direction is.
///
/// # What this is for
///
/// A keyexpr id is minted by a session and is a fact about that session.
/// [`crate::agg::KeyexprSpaces`] used to key its tables by the flow's own
/// direction, which is right only while a session has ONE link: under
/// `transport/unicast/max_links: 2` a `DeclKexpr` leaves on the link that was
/// dialled first and the data using the alias may leave on the second, and a
/// per-flow table then holds the declaration in one instance and the reference
/// in another. It never cross-resolved — the conservative direction — it simply
/// could not resolve.
///
/// This is the map that raises the unit. Nothing else about the rule changes:
/// two sessions still get separate tokens and their id `3`s stay unrelated.
///
/// # Why the node pair IS the session, exactly
///
/// Not an approximation, and this was checked upstream rather than assumed.
/// zenoh keeps established unicast transports in
/// `HashMap<ZenohIdProto, Arc<dyn TransportUnicastTrait>>`
/// (`zenoh-transport-1.10.0/src/unicast/manager.rs:108`) and dispatches an
/// arriving link on `guard.get(&config.zid)`
/// (same file, `:800`): a zid it already holds a transport for means the link
/// JOINS that transport, and only an unknown zid makes a new one. So a pair of
/// zids can hold at most one unicast session, and grouping by the pair is the
/// session rather than a band around it.
///
/// ⚠ The version read is the one this machine has provisioned in the registry
/// cache — 1.10.0, where `CLAUDE.md`'s reference paragraph says 1.5.0. The file
/// and lines are cited so the next reader can re-run the check rather than
/// inherit it.
///
/// # What it CANNOT group, and why that is the fallback and not a bug
///
/// [`NodeCensus`] records a link only where BOTH ends named themselves with an
/// INIT on one flow — see the module docs for why less than you would think
/// counts. A capture that starts mid-session has no handshake in it, so its
/// flows appear in no link, [`Self::owners`] answers
/// [`crate::agg::SpaceOwner::Flow`] for them, and resolution reaches exactly as
/// far as it did before R2457. That is the honest answer for such a flow, and
/// it is REPORTED as such: a reference missed under a `Flow` owner is
/// [`crate::agg::UnresolvedCause::NoSession`], which tells a consumer the
/// declaration may be one flow over rather than absent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionGrouping {
    /// Per list index, the owner of each direction. Absent for a list this
    /// capture could not attribute to a session.
    by_list: alloc::collections::BTreeMap<usize, [crate::agg::SpaceOwner; 2]>,
    /// R2757 (open debt 790) — per list index, the ZID each direction
    /// announced, in the same `[A, B]` order as [`Self::by_list`].
    ///
    /// # Why this is kept rather than re-derived
    ///
    /// [`Self::of`] already holds the census the zids live in, and until this
    /// round it DROPPED it: `session_grouping` is
    /// `SessionGrouping::of(&nodes(d))`, so the identity was in hand at
    /// derivation and thrown away. Anything downstream that then wanted a node
    /// had to walk the capture a second time and would have been a second
    /// spelling — the failure `crate::payload`'s `kind` comment names, one
    /// plane over.
    ///
    /// # Why owned bytes
    ///
    /// The census is a local of [`session_grouping`] and does not outlive it,
    /// so a borrow here could not name a lifetime. Owning the four-to-sixteen
    /// bytes of a zid per attributed list is the smaller price, and it makes
    /// this type self-contained: a caller holding a `SessionGrouping` needs
    /// nothing else to answer "which node".
    ///
    /// # Why the same map cannot carry it
    ///
    /// [`crate::agg::SpaceOwner::Session`] interns `(session, node)` into one
    /// token, and the token is not invertible — two different nodes of two
    /// different sessions are two tokens with nothing in them to recover a
    /// node from. The owner answers "which id space"; this answers "whose", and
    /// they are different questions that happen to be keyed alike.
    zids_by_list: alloc::collections::BTreeMap<usize, [alloc::vec::Vec<u8>; 2]>,
    /// Every zid the capture NAMES, in the order the node census first met
    /// them: the set a selector's zid prefix is read against.
    ///
    /// Not the zids of [`Self::zids_by_list`], which are the ones a RECORD can
    /// carry. A node that only said HELLO, or whose flow had no second
    /// handshake, is on the node plane a reader copies a prefix from, so a
    /// prefix that begins it and another node is ambiguous whether or not the
    /// capture holds a record the first one sent.
    named: alloc::vec::Vec<alloc::vec::Vec<u8>>,
    /// Per list index, the flow's word for whether its bytes are zenoh, as the
    /// census held it ([`NodeCensus::words`]). Indexed by list and not keyed by
    /// the attributed lists alone: a flow whose handshake nobody saw has a word
    /// and no session.
    words: alloc::vec::Vec<Option<crate::session_table::ZenohVerdict>>,
    /// Per list index, the capture interface each packet of each direction of
    /// its flow was read off, as the census held them
    /// ([`NodeCensus::interfaces`]), indexed as [`Self::words`] is.
    interfaces: alloc::vec::Vec<Option<alloc::sync::Arc<[crate::ip_facts::InterfaceRuns; 2]>>>,
    /// The names the capture gives its interfaces: what a selector's `iface`
    /// terms are read against ([`Self::resolve`]).
    interface_names: crate::filter::InterfaceNames,
    /// Per list index, how long a message takes from the capture to each end and
    /// one back, as the census held it, indexed as [`Self::words`] is.
    round_trips_ns: alloc::vec::Vec<Option<[Option<u64>; 2]>>,
    /// How many distinct sessions the links named.
    sessions: usize,
}

impl SessionGrouping {
    /// Derive the grouping from a census's links.
    ///
    /// # The unit, spelled
    ///
    /// A SESSION is an unordered pair of node indices — see the type docs for
    /// the upstream reading that makes the pair exact. A SIDE is a
    /// `(session, node)`, and it is that and not the node alone because one
    /// node holds a separate session, and so a separate id space, with each
    /// peer it talks to.
    pub fn of(census: &NodeCensus) -> Self {
        use alloc::collections::BTreeMap;

        // The session a node PAIR stands under, and the side token a
        // `(session, node)` stands under. Both interned in link order, so the
        // tokens a capture hands out do not depend on map internals.
        let mut sessions: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut sides: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut by_list = BTreeMap::new();
        let mut zids_by_list = BTreeMap::new();
        for link in census.links() {
            let pair = (link.a.min(link.b), link.a.max(link.b));
            let next = sessions.len();
            let session = *sessions.entry(pair).or_insert(next);
            let mut token = |node: usize| {
                let next = sides.len();
                crate::agg::SpaceOwner::Session(*sides.entry((session, node)).or_insert(next))
            };
            // Direction A is `link.a` and B is `link.b`: `observe_flow` fills
            // `ends` by `dir_index(frame.direction)` and hands them to
            // `record_link` in that order. Reversing them here would resolve
            // every reference against the peer's table, which is the failure
            // `KeyexprSpaces::resolve` documents as never happening.
            by_list.insert(link.list, [token(link.a), token(link.b)]);
            // R2757 (open debt 790) — the zids, in the SAME order and from the
            // SAME `link.a` / `link.b`, so the two maps cannot drift: whatever
            // the comment above settles about Direction settles this too.
            zids_by_list.insert(
                link.list,
                [
                    census.nodes()[link.a].zid.clone(),
                    census.nodes()[link.b].zid.clone(),
                ],
            );
        }
        Self {
            sessions: sessions.len(),
            by_list,
            zids_by_list,
            named: census.nodes().iter().map(|n| n.zid.clone()).collect(),
            words: census.words().to_vec(),
            interfaces: census.interfaces().to_vec(),
            interface_names: census.interface_names().clone(),
            round_trips_ns: census.round_trips_ns.clone(),
        }
    }

    /// `filter` read against what THIS capture names: its `iface` terms
    /// against the capture's interface names, then its `zid` terms against the
    /// capture's zids ([`crate::filter::Filter::resolved_against`]). The one
    /// reading every whole-capture plane judges its records with.
    pub fn resolve(&self, filter: &crate::filter::Filter) -> crate::filter::ResolvedFilter {
        filter
            .interfaces_named_by(&self.interface_names)
            .resolved_against(&self.named)
    }

    /// Whether the facts of the grouping a fold that reads `moving` judged by are
    /// the same under `later`: each list `self` held a word of has it still,
    /// wherever `lists` says it stands now. The place of a list is not the
    /// grouping's (`crate::Dissection::goes_on_since` asks it).
    ///
    /// The interfaces are not among them: a packet's interface is fixed when
    /// the packet is read, and the description that names it comes before the
    /// first packet that names it, so an `iface` term's answer about a row
    /// already judged does not move.
    fn moving_facts_hold(
        &self,
        later: &Self,
        lists: &ListMoves,
        moving: crate::filter::MovingFacts,
    ) -> bool {
        let words_hold = || {
            self.words
                .iter()
                .enumerate()
                .all(|(list, word)| later.words.get(lists.list(list)) == Some(word))
        };
        !moving.word || words_hold()
    }

    /// Whether the lists `self` attributed have under `later` the owners and the
    /// zids they had, and what became of both names: the lists as `lists` says
    /// they moved, and the sides' tokens, which are handed out in the order of
    /// the lists and so turn when a session is named before another. `None` when
    /// an owner or a zid is another one, not another name of the same.
    fn renamed_to(&self, later: &Self, lists: ListMoves) -> Option<ListMoves> {
        let zids_hold = self
            .zids_by_list
            .iter()
            .all(|(list, zids)| later.zids(lists.list(*list)) == Some(zids));
        if !zids_hold {
            return None;
        }
        let mut renamed = alloc::vec::Vec::with_capacity(2 * self.by_list.len());
        for (list, was) in &self.by_list {
            let now = later.by_list.get(&lists.list(*list))?;
            renamed.extend(was.iter().copied().zip(now.iter().copied()));
        }
        lists.with_sessions(renamed)
    }

    /// Whether a fold made under `self` may be CONTINUED under `later`: the
    /// capture grew, and nothing a message already folded was judged by has
    /// moved.
    ///
    /// Everything the grouping derives from the census (the owners, the zids,
    /// the named nodes, the session count) must be exactly as it was, but for the
    /// names `lists` and the order of the lists give them: the answer is what a
    /// kept state renames by, and `None` when it cannot be continued. The words
    /// are different in kind, and count only for a fold whose selector reads
    /// them (`moving.word`): a capture that gained a list has one more of them,
    /// and the lists the fold had taken have the words they had. A flow whose
    /// word MOVED (its first Init arrived) is a change, because a selector that
    /// reads `zenoh` judged the earlier messages of that flow by the old word.
    /// Ordinary equality would restart every fold each time a flow appeared, and
    /// again when its first Init did, for a selector that never asked. The
    /// interfaces only grow with the packets, and the rows already judged keep
    /// theirs. A flow's round trips are said by its opening, which no message of
    /// it comes before.
    ///
    /// Destructured, so a field this type gains is a compile error here until
    /// someone decides which of the two kinds it is.
    pub(crate) fn continues_as(
        &self,
        later: &Self,
        lists: ListMoves,
        moving: crate::filter::MovingFacts,
    ) -> Option<ListMoves> {
        let Self {
            by_list,
            zids_by_list,
            named,
            words: _,
            interfaces: _,
            interface_names: _,
            round_trips_ns: _,
            sessions,
        } = self;
        // As many attributed lists as before, and every one of them among the
        // later: the same lists.
        let same = by_list.len() == later.by_list.len()
            && zids_by_list.len() == later.zids_by_list.len()
            && named == &later.named
            && sessions == &later.sessions
            && self.moving_facts_hold(later, &lists, moving);
        if !same {
            return None;
        }
        self.renamed_to(later, lists)
    }

    /// Whether a reader that judged messages under `self` may go on under
    /// `later`, its lists standing where `lists` says, and what it renames what it
    /// keeps by: nothing it judged by moved ([`Self::continues_as`]), or, for one
    /// that `regroups`, a session was given to lists it took no network message
    /// of ([`Self::regroups_as`]). The one question every memory kept between
    /// calls asks of the grouping ([`crate::Dissection::goes_on_since`]).
    pub(crate) fn goes_on_as(
        &self,
        later: &Self,
        lists: ListMoves,
        moving: crate::filter::MovingFacts,
        regroups: bool,
        quiet: impl Fn(usize) -> bool,
    ) -> Option<ListMoves> {
        if regroups {
            // What this asks holds wherever `continues_as` does.
            self.regroups_as(later, lists, moving, quiet)
        } else {
            self.continues_as(later, lists, moving)
        }
    }

    /// Whether a fold made under `self` may go on under `later` though the two
    /// differ, because nothing a message already folded was judged by has moved:
    /// every list `self` attributed has the same owners and zids under
    /// `later`, and every list `later` attributes and `self` did not is one
    /// whose messages the fold took carry no network message (`quiet` says so
    /// of a list), so no record, declaration or request of it was read under the
    /// fallback owner. That is a session's handshake read before its link was
    /// complete, which is how every session after the first begins.
    ///
    /// The named zids are not compared: only a selector's `zid` terms read
    /// them, and a fold whose selector has one does not ask
    /// (`OrderedFold::regroups`): its transport messages, which a quiet list
    /// does carry, are judged by nothing else of the grouping that moves
    /// (`Term::reads_of_the_census`). Nor is the session count, which no
    /// fold reads. The words count as for [`Self::continues_as`]. A list whose
    /// owners are numbered again (a session named on a list in front of it takes
    /// the numbers its own had) keeps them under their new numbers; one whose
    /// owners are others is a change, and the fold begins again.
    fn regroups_as(
        &self,
        later: &Self,
        lists: ListMoves,
        moving: crate::filter::MovingFacts,
        quiet: impl Fn(usize) -> bool,
    ) -> Option<ListMoves> {
        let Self {
            by_list,
            zids_by_list: _,
            named: _,
            words: _,
            interfaces: _,
            interface_names: _,
            round_trips_ns: _,
            sessions: _,
        } = self;
        let attributed: alloc::collections::BTreeSet<usize> =
            by_list.keys().map(|list| lists.list(*list)).collect();
        let goes_on = later
            .by_list
            .keys()
            .filter(|list| !attributed.contains(list))
            .all(|list| quiet(*list))
            && self.moving_facts_hold(later, &lists, moving);
        if !goes_on {
            return None;
        }
        self.renamed_to(later, lists)
    }

    /// Every zid the capture names, in the order its node census first met
    /// them.
    ///
    /// What a `zid` term of a selector is read against
    /// ([`crate::filter::Filter::resolved_against`]): a prefix is judged among
    /// THESE, so the same selector can mean one node here and be ambiguous in
    /// another capture. Empty for a grouping that holds no census, which is the
    /// honest answer for a caller that has none, and leaves every value judged
    /// as written.
    pub fn named_zids(&self) -> &[alloc::vec::Vec<u8>] {
        &self.named
    }

    /// The two owners for one message list.
    ///
    /// [`crate::agg::SpaceOwner::Flow`] on both sides for a list this capture
    /// could not attribute — which is the pre-R2457 behaviour, kept as the
    /// fallback the type docs describe.
    pub fn owners(&self, list: usize) -> [crate::agg::SpaceOwner; 2] {
        self.by_list.get(&list).copied().unwrap_or([
            crate::agg::SpaceOwner::Flow { list, side: 0 },
            crate::agg::SpaceOwner::Flow { list, side: 1 },
        ])
    }

    /// R2757 (open debt 790) — the two ZIDs for one message list, `[A, B]`.
    ///
    /// `None` for a list this capture could not attribute, and that is a
    /// DIFFERENT shape from [`Self::owners`] on purpose. An owner has a
    /// meaningful fallback — an unattributed flow still has its own id space,
    /// so [`crate::agg::SpaceOwner::Flow`] is an answer. A node does not: a
    /// flow whose handshake this capture never saw announced no zid to anyone,
    /// and inventing a stand-in would report an identity nobody sent. The
    /// absence is the honest answer, and it is the same absence
    /// [`crate::filter::RecordView::keyexpr`] already spells.
    ///
    /// Both ends are present or neither is: [`ObservedLink`] exists only where
    /// both named themselves, which is what makes an array rather than two
    /// options the truthful type here.
    pub fn zids(&self, list: usize) -> Option<&[alloc::vec::Vec<u8>; 2]> {
        self.zids_by_list.get(&list)
    }

    /// R2757 (open debt 790) — everything a frame-level walk needs about one
    /// list, as the single value those doors take.
    ///
    /// A list this grouping could not attribute answers exactly as
    /// [`ListContext::unattributed`] does, and that is not a coincidence to be
    /// tidied away: "this capture never saw the handshake" and "this caller
    /// holds no census" are the same fact about what is KNOWN, even though they
    /// are different facts about why. The record-level vocabulary
    /// ([`crate::filter::RecordView::zid`]) has one absence, so this has one too.
    pub fn context(&self, list: usize) -> ListContext<'_> {
        ListContext {
            list,
            zids: self.zids(list),
            place: None,
            zenoh: self.words.get(list).copied().flatten(),
            interfaces: self.interfaces.get(list).and_then(|runs| runs.as_deref()),
            message: None,
            produced: None,
            round_trips_ns: self
                .round_trips_ns
                .get(list)
                .copied()
                .flatten()
                .unwrap_or_default(),
        }
    }

    /// How many distinct sessions the links named.
    ///
    /// A session with two links is ONE here, which is the whole point: read
    /// beside [`Self::grouped_lists`], a session count below the list count is
    /// what a multilink capture looks like.
    pub fn sessions(&self) -> usize {
        self.sessions
    }

    /// How many message lists were attributed to a session.
    ///
    /// The rest fall back to per-flow spaces. A reader comparing this with the
    /// number of lists in the capture learns how much of it began mid-session.
    pub fn grouped_lists(&self) -> usize {
        self.by_list.len()
    }
}

/// The grouping for a whole capture, in one call.
///
/// The ordering this plane imposes, named where a caller meets it: the node
/// census must be complete BEFORE the first keyexpr fold, because the fold
/// resolves as it walks and a session it learns about later cannot retroactively
/// bind an alias an earlier record referenced. See `crate::agg::aggregate_where`
/// for what that costs and why the alternatives were not taken.
pub fn session_grouping(dissection: &crate::Dissection) -> SessionGrouping {
    SessionGrouping::of(&nodes(dissection))
}

/// R2459 (open-debt item 704) — the `Dissection::message_lists` index of each
/// STREAM flow's list, in `Dissection::flows` order.
///
/// # Why a door, and why HERE
///
/// [`SessionGrouping::owners`] is keyed by the position in
/// `Dissection::message_lists`, which the census planes get for free because
/// they ARE that walk. A renderer keyed on the two FLOW TABLES is not, and it
/// cannot compute the position either: a datagram flow contributes one list
/// PLUS one per QUIC stream PLUS one for its RFC 9221 datagrams, so
/// `flows.len() + i` is right only for a capture that holds no QUIC flow. Two
/// such renderers exist — `crate::fields_json` and `wz-analyze`'s field
/// listing — and a second copy of this derivation is exactly the drift
/// `Dissection::message_lists` was made to end.
///
/// It lives beside the grouping rather than on `Dissection` because it answers
/// that type's OWN question, inverted: `owners` maps a list index to a pair of
/// spaces, and this maps a row of a flow table to its list index. One module
/// owns the key space both directions.
///
/// DERIVED by reading the ORIGINS rather than by counting: every list whose
/// origin is `MessageListOrigin::Stream` is one row of `flows()` in order,
/// because that walk is the only producer of that origin.
pub fn stream_list_indices(dissection: &crate::Dissection) -> alloc::vec::Vec<usize> {
    list_indices(dissection, |origin| {
        matches!(origin, crate::MessageListOrigin::Stream)
    })
}

/// R2459 (open-debt item 704) — the `Dissection::message_lists` index of each
/// DATAGRAM flow's CLEARTEXT list, in `Dissection::datagram_flows` order.
///
/// [`stream_list_indices`] carries the argument for both. The cleartext list is
/// `MessageListOrigin::Datagram`, whose only producer is the first entry of
/// `DatagramDissection::frame_lists_with_origin`, so the k-th such list is the
/// k-th row of that table.
///
/// ⚠ This names the flow's FIRST list, not its only one. A caller that wants
/// the flow's whole id space has to fold over
/// `DatagramDissection::frame_lists`: the QUIC sub-lists carry declarations
/// too, and open-debt item 705 is the three production walks that do not.
pub fn datagram_list_indices(dissection: &crate::Dissection) -> alloc::vec::Vec<usize> {
    list_indices(dissection, |origin| {
        matches!(origin, crate::MessageListOrigin::Datagram)
    })
}

/// R2460 (open-debt item 705) — the `Dissection::message_lists` index of EVERY
/// list a datagram flow holds, one row per `Dissection::datagram_flows` entry
/// and in `DatagramDissection::frame_lists_with_origin` order.
///
/// # Why the flow's whole span and not only its first list
///
/// [`datagram_list_indices`] names the CLEARTEXT list, which is the one the two
/// field documents render. The declarations are not all there: a QUIC sub-list
/// carries `DeclKexpr` too, and the three production walks that absorbed
/// `flow.frames` alone left those out of every per-flow table. The census
/// planes never had the defect because they walk
/// `Dissection::message_lists` — every list, one `KeyexprSpaces` — so the two
/// renderings of one capture disagreed about whether an id resolves.
///
/// # Why an index per list rather than the flow's one owner reused
///
/// [`SessionGrouping`] is keyed by LIST — see [`ObservedLink::list`], and
/// `by_list` above — because a link is recorded only where both ends sent an
/// INIT on that list. A QUIC sub-list whose stream carried the handshake gets
/// the SAME `agg::SpaceOwner::Session` token as its flow's cleartext list, and
/// one that did not gets the `agg::SpaceOwner::Flow` fallback. Reusing the
/// cleartext owner for every sub-list would resolve references the census
/// leaves unresolved — more generous than the plane this is supposed to agree
/// with, which is the same class of defect pointing the other way.
///
/// DERIVED, not counted: the enumeration emits a flow's lists contiguously and
/// `MessageListOrigin::Datagram` is the first of each run, so a row opens at
/// that origin and the QUIC origins join the row already open. `flows.len() + i`
/// is what this replaces, and it is right only for a capture holding no QUIC
/// flow.
pub fn datagram_flow_list_indices(
    dissection: &crate::Dissection,
) -> alloc::vec::Vec<alloc::vec::Vec<usize>> {
    let mut rows: alloc::vec::Vec<alloc::vec::Vec<usize>> = alloc::vec::Vec::new();
    for (list, (_, origin, _)) in dissection.message_lists_with_origin().enumerate() {
        match origin {
            crate::MessageListOrigin::Datagram => rows.push(alloc::vec![list]),
            crate::MessageListOrigin::QuicStream(_) | crate::MessageListOrigin::QuicDatagram => {
                // Cannot precede its own `Datagram` — the enumeration emits the
                // cleartext list first for every flow. Skipped rather than
                // panicking if that ever stops holding, because a renderer is
                // the wrong place to learn it: the zip below is what would then
                // be short, and it is checked there.
                if let Some(row) = rows.last_mut() {
                    row.push(list);
                }
            }
            crate::MessageListOrigin::Stream | crate::MessageListOrigin::Serial => {}
        }
    }
    rows
}

/// R2460 (open-debt item 705) — fold a datagram flow's NON-cleartext lists into
/// `spaces`, each under its own owners.
///
/// # The division of labour, and why the cleartext list is not here
///
/// The cleartext list is folded by the caller, one frame at a time, INTERLEAVED
/// with rendering that list's rows: an id has to resolve through the binding
/// that was live when the record travelled, or a replay re-publishes a payload
/// under a name the sender never used. The sub-lists are folded whole, which is
/// the generous form, and `wz-analyze`'s stream half states the reason for the
/// identical decision about its own sink rows: a recovered row does not travel
/// with the frame that produced it, so there is no point in the sequence to
/// fold up to.
///
/// # The order is the census's, which is the whole point
///
/// `DatagramDissection::frame_lists_with_origin` runs Datagram → QuicStream* →
/// QuicDatagram, and `agg::aggregate_grouped` sees those same lists in that
/// same order because both project `Dissection::message_lists`. Folding here,
/// after the caller's cleartext pass and before the next flow, puts this walk
/// on the census's schedule — so the two renderings of one capture answer the
/// same way about whether an id resolves, which is the disagreement item 705
/// names.
///
/// Ends by re-entering the cleartext list's owners, so a caller that renders
/// more of this flow afterwards is in the state it was in. The only effect on
/// such a caller is the absorption.
pub fn absorb_datagram_sublists(
    flow: &crate::DatagramDissection,
    lists: &[usize],
    grouping: &SessionGrouping,
    spaces: &mut crate::agg::KeyexprSpaces,
) {
    let mut pairs = flow.frame_lists_with_origin().zip(lists.iter());
    // The cleartext list, dropped: see the division of labour above.
    let _ = pairs.next();
    for ((_, messages), &list) in pairs {
        spaces.enter_flow(grouping.owners(list));
        for frame in messages {
            spaces.absorb_frame(&frame);
        }
    }
    if let Some(&cleartext) = lists.first() {
        spaces.enter_flow(grouping.owners(cleartext));
    }
}

/// The one walk both doors above project, so a producer added to
/// `Dissection::message_lists_with_origin` moves both at once.
fn list_indices(
    dissection: &crate::Dissection,
    want: impl Fn(crate::MessageListOrigin) -> bool,
) -> alloc::vec::Vec<usize> {
    dissection
        .message_lists_with_origin()
        .enumerate()
        .filter(|(_, (_, origin, _))| want(*origin))
        .map(|(list, _)| list)
        .collect()
}

// R311y851 — `pub(crate)`, on the precedent `exchange::tests` set and with the
// same trade named: the census EXPORT's end-to-end test needs a capture in
// which two nodes named themselves, and the INIT builder for one lives here.
// The alternative is a second hand-laid INIT layout in `census_json::tests`,
// which is the copy that drifts — and this one is already pinned against the
// real decoder by the tests below it. The cost is that `cfg(test)` visibility
// widens to the crate -> [[feedback_cfg_test_is_a_widener_not_a_gate]].
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::datagram_tests::{
        init_message, raweth_packet, scout_message, tcp_packet, udp_packet, SCOUT_GROUP,
    };
    use crate::link::LINKTYPE_ETHERNET;
    use crate::Dissection;

    /// R311y714 (§1.1f) — a unicast handshake names BOTH nodes, and that pair
    /// is a link.
    ///
    /// The claim the plane exists for: the answer is keyed by zid, not by the
    /// 5-tuple the flow table is keyed by.
    #[test]
    fn a_handshake_names_two_nodes_and_the_link_between_them() {
        let mut d = Dissection::new();
        // INIT each way on ONE tcp flow, with different zids.
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &tcp_packet(1000, &framed_init(&[0xA1; 4])),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(2000, &framed_init(&[0xB2; 4])),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.nodes().len(), 2, "{:?}", census.nodes());
        assert!(
            census.node(&[0xA1; 4]).is_some() && census.node(&[0xB2; 4]).is_some(),
            "both zids must be named: {:?}",
            census.nodes()
        );
        assert_eq!(census.links().len(), 1, "{:?}", census.links());
        let link = &census.links()[0];
        assert_ne!(link.a, link.b, "a link is between two DIFFERENT nodes");
    }

    /// R311y714 — one INIT is not a link.
    ///
    /// A node that sent an INIT nobody answered is a node, and reporting it as
    /// connected would be a topology assembled from an intention.
    #[test]
    fn one_end_naming_itself_is_a_node_and_not_a_link() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &tcp_packet(1000, &framed_init(&[0xA1; 4])),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.nodes().len(), 1);
        assert!(census.links().is_empty(), "{:?}", census.links());
    }

    /// R311y714 — THE DISCRIMINATOR: an INIT the LINK cannot carry names a zid
    /// and establishes nothing.
    ///
    /// R311y608 measured that pico gives a raweth link the multicast transport,
    /// whose receive path takes an INIT and does nothing with it. So no session
    /// exists for such a message, and a census that let it establish a link
    /// would report a topology no participant agrees with. The zid was on the
    /// wire, so it is still SEEN — the two statements are kept apart.
    #[test]
    fn an_inadmissible_init_names_a_node_but_establishes_no_link() {
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &raweth_packet(&init_message()));
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.nodes().len(), 1, "the zid was on the wire");
        let node = &census.nodes()[0];
        assert_eq!(node.evidence.init, 0, "and it establishes nothing");
        assert_eq!(node.evidence.inadmissible, 1, "counted as what it is");
        assert!(census.links().is_empty(), "{:?}", census.links());
    }

    /// R311y714 — the SCOUTING list is a producer of its own.
    ///
    /// The compiler found this one: `Hello` was an unconstructible evidence
    /// kind because a scouting message never enters `frames`. A capture whose
    /// whole content is discovery — which is what a first look at a deployment
    /// is — reports zero nodes without this walk.
    #[test]
    fn a_discovery_only_capture_still_names_its_nodes() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet([192, 168, 1, 5], 43210, SCOUT_GROUP, 7446, &scout_message()),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(
            census.nodes().len(),
            1,
            "the scout named its asker: {:?}",
            census.nodes()
        );
        assert_eq!(census.nodes()[0].evidence.scout, 1);
        assert!(
            census.nodes()[0].flows.len() == 1,
            "and the flow it was seen on is kept"
        );
    }

    /// R311y714 — the DATAGRAM table's transport messages count too.
    ///
    /// `flows()` is the stream half. A multicast JOIN is how a peer announces
    /// itself on a group, and a census built from the stream table alone misses
    /// every one of them — the omission this workspace has now been told about
    /// four times.
    #[test]
    fn a_multicast_join_names_the_node_that_announced_itself() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet(
                [10, 0, 0, 1],
                7447,
                [224, 0, 0, 224],
                7447,
                &join_message(&[0xC3; 4]),
            ),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.nodes().len(), 1, "{:?}", census.nodes());
        assert_eq!(census.nodes()[0].evidence.join, 1);
        assert!(
            census.links().is_empty(),
            "a JOIN announces to a group; its other end is every listener, \
             which is not a pair"
        );
    }

    /// R311y714 (§1.1f) — traffic is credited to the node that SENT it, and
    /// what cannot be credited is stated rather than divided away.
    ///
    /// [REDACTED-REQ] asks for occupancy against the whole, and the trap is the
    /// denominator: a capture that joins a session already in progress carries
    /// no handshake, so no direction has an owner. Sharing out only the
    /// attributed bytes would make such a capture read as a tidy 100% for
    /// whoever happened to be identified, and the figure would IMPROVE as
    /// attribution got worse.
    #[test]
    fn traffic_is_credited_to_its_sender_and_the_rest_is_said_aloud() {
        let mut d = Dissection::new();
        // A handshake each way, then a keepalive from the A side only.
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &tcp_packet(1000, &framed_init(&[0xA1; 4])),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(2000, &framed_init(&[0xB2; 4])),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            2,
            &tcp_packet(
                1000 + framed_init(&[0xA1; 4]).len() as u32,
                &framed_keepalive(),
            ),
        );
        d.finish();

        let census = nodes(&d);
        let a = census
            .nodes()
            .iter()
            .position(|n| n.zid == [0xA1; 4])
            .expect("the A-side node");
        let b = census
            .nodes()
            .iter()
            .position(|n| n.zid == [0xB2; 4])
            .expect("the B-side node");
        assert!(
            census.nodes()[a].wire_bytes > census.nodes()[b].wire_bytes,
            "A sent two units and B one: {:?}",
            census.nodes()
        );
        assert_eq!(
            census.unattributed_bytes(),
            0,
            "every direction on this flow has an owner"
        );
        // Truncated basis points: two nodes lose at most two. Asserted as the
        // stated range rather than as equality, because equality would pass
        // only by luck of these byte counts and would break on the next
        // fixture for a reason that is not a defect.
        let sum = census.share_bp(a).unwrap() + census.share_bp(b).unwrap();
        assert!(
            (9_998..=10_000).contains(&sum),
            "the two shares are the whole capture, less truncation: {sum}"
        );
    }

    /// R311y715 (§C G6) — the share a READER sees, in both renderings at once.
    ///
    /// The census's own denominator has been pinned since R311y714; the
    /// CONVERSION that turns its basis points into the percentage a person
    /// reads had nothing on it. Changing the text render's divisor from 100 to
    /// 1000 left all 392 tests green — a figure ten times wrong on the page,
    /// while the JSON beside it stayed right, which is the two-renderings
    /// disagreement R311y664 measured the hard way.
    ///
    /// The existing CLI test could not catch it: its capture is scouting-only,
    /// so every share is `null` and the text prints a zero that is zero under
    /// any divisor. A share must be NON-ZERO for its conversion to be visible.
    #[test]
    fn the_printed_percentage_and_the_exported_basis_points_are_one_figure() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &tcp_packet(1000, &framed_init(&[0xA1; 4])),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(2000, &framed_init(&[0xB2; 4])),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            2,
            &tcp_packet(
                1000 + framed_init(&[0xA1; 4]).len() as u32,
                &framed_keepalive(),
            ),
        );
        d.finish();

        let census = nodes(&d);
        let report = crate::report::CaptureReport::of(&d).with_nodes(&census);
        let text = report.to_text();
        let json = report.to_json();

        // ANTI-VACUITY: a share of zero is zero under any divisor, so the
        // fixture must state a real one before anything below means anything.
        for i in 0..census.nodes().len() {
            let bp = census
                .share_bp(i)
                .expect("every direction on this flow has an owner");
            assert!(bp > 0, "node {i} must carry traffic: {text}");
            assert!(
                json.contains(&alloc::format!("\"share_bp\":{bp}")),
                "the export states the basis points as they are: {json}"
            );
            assert!(
                text.contains(&alloc::format!("share {}.{:02}%", bp / 100, bp % 100)),
                "and the page states the SAME figure as a percentage: {text}"
            );
        }

        // Read back what the page actually prints, rather than recomputing it:
        // the percentages a reader sees must add up to the capture.
        let printed: alloc::vec::Vec<u32> = text
            .split("-- share ")
            .skip(1)
            .filter_map(|rest| rest.split('%').next())
            .filter_map(|p| {
                let (whole, frac) = p.split_once('.')?;
                Some(whole.parse::<u32>().ok()? * 100 + frac.parse::<u32>().ok()?)
            })
            .collect();
        assert_eq!(printed.len(), census.nodes().len(), "one line each: {text}");
        let sum: u32 = printed.iter().sum();
        assert!(
            (9_998..=10_000).contains(&sum),
            "the printed percentages are the whole capture, less truncation: \
             {printed:?}"
        );
    }

    /// R311y714 (§1.1f) — THE DENOMINATOR. A share is of the whole capture,
    /// not of the part this reader could attribute.
    ///
    /// Written because the first version of the test above did NOT bind this:
    /// changing the divisor to the attributed bytes alone left every assertion
    /// green. The fixture that catches it needs PARTIAL attribution — one flow
    /// with a handshake and one without — and then the difference is the whole
    /// point: over the attributed part the identified node reads as 100%, and
    /// over the capture it reads as its actual share of the traffic.
    #[test]
    fn a_share_is_of_the_whole_capture_and_not_of_the_attributed_part() {
        let mut d = Dissection::new();
        // Flow 1: a full handshake, so both directions have an owner.
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &tcp_packet(1000, &framed_init(&[0xA1; 4])),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(2000, &framed_init(&[0xB2; 4])),
        );
        // Flow 2: a DIFFERENT 5-tuple carrying traffic with no handshake in the
        // capture — the mid-session flow, whose bytes belong to nobody this
        // reader can name.
        let mut other = tcp_packet(3000, &framed_keepalive());
        other[26] = 99;
        d.push_packet(LINKTYPE_ETHERNET, 2, &other);
        d.finish();

        assert!(
            d.byte_residue().recovered > 0,
            "the fixture must carry bytes at all"
        );
        let census = nodes(&d);
        assert!(
            census.unattributed_bytes() > 0 && census.attributed_bytes() > 0,
            "the fixture must be PARTIALLY attributed, or it cannot see the \
             difference: attributed {}, unattributed {}",
            census.attributed_bytes(),
            census.unattributed_bytes()
        );
        let sum: u32 = (0..census.nodes().len())
            .map(|i| census.share_bp(i).unwrap())
            .sum();
        assert!(
            sum < 10_000,
            "the named nodes cannot be the whole capture while some of it is \
             uncredited: {sum} bp"
        );
    }

    /// R311y714 — the same capture WITHOUT its handshake attributes nothing,
    /// and says so.
    ///
    /// The mid-session capture, which is the ordinary case on a deployment
    /// somebody is debugging. Not a degenerate input: it is the input.
    #[test]
    fn a_capture_with_no_handshake_attributes_nothing_and_says_so() {
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &framed_keepalive()));
        d.finish();

        let census = nodes(&d);
        assert!(census.nodes().is_empty(), "no node named itself");
        assert!(
            census.unattributed_bytes() > 0,
            "and the bytes are counted as uncredited rather than dropped"
        );
        assert_eq!(census.attributed_bytes(), 0);
        assert_eq!(
            census.share_bp(0),
            None,
            "a share over an empty numerator must be absent, not zero"
        );
    }

    /// One length-prefixed KeepAlive.
    fn framed_keepalive() -> Vec<u8> {
        alloc::vec![1, 0, wz_session_core::wire_const::T_MID_KEEP_ALIVE]
    }

    /// R311y714 (§1.1f, [REDACTED-REQ]) — a node says WHERE it can be reached, and
    /// the census keeps it.
    ///
    /// The other half of an identity: a zid answers "who" and a locator
    /// answers "where", and a reader holding a deployment's config has the
    /// second and not the first. Taken from the HELLO's own list and never
    /// from the flow's addresses — across a NAT those are different claims,
    /// and the NAT case is the reason this plane is keyed by zid at all.
    #[test]
    fn a_hello_tells_the_census_where_its_node_can_be_reached() {
        let mut d = Dissection::new();
        // The SCOUT first, so the HELLO answering it is read as an answer.
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet([192, 168, 1, 5], 43210, SCOUT_GROUP, 7446, &scout_message()),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &udp_packet(
                [192, 168, 1, 9],
                7447,
                [192, 168, 1, 5],
                43210,
                &crate::datagram_tests::hello_with_locators(),
            ),
        );
        d.finish();

        let census = nodes(&d);
        let responder = census
            .nodes()
            .iter()
            .find(|n| n.evidence.hello > 0)
            .expect("the HELLO named its sender");
        assert_eq!(
            responder.locators,
            alloc::vec![String::from(crate::datagram_tests::PEER_LOCATOR)],
            "the advertised locator is what a config file can be matched \
             against: {responder:?}"
        );
        // The asker advertised nothing, and an empty list is the honest answer
        // rather than the address this capture happened to see it from.
        let asker = census
            .nodes()
            .iter()
            .find(|n| n.evidence.scout > 0)
            .expect("the SCOUT named its asker");
        assert!(asker.locators.is_empty(), "{asker:?}");
    }

    /// R311y714 — the node plane ALONE on a report page.
    ///
    /// Required by the solo-plane-page lint, and the lint's reason is measured
    /// history: R311y618 severed one leg of `is_complete` and 229 tests stayed
    /// green, because every page carrying that plane also carried another one
    /// that produced the verdict. A plane that has never been alone on a page
    /// is a plane whose own contribution nothing checks.
    #[test]
    fn the_node_plane_alone_on_a_page_still_reports() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet([192, 168, 1, 5], 43210, SCOUT_GROUP, 7446, &scout_message()),
        );
        d.finish();
        let census = nodes(&d);
        let report = crate::report::CaptureReport::of(&d).with_nodes(&census);
        assert!(
            report.is_complete(),
            "a scouting capture with nothing missing is complete: {}",
            report.to_text()
        );
        assert!(
            report.to_text().contains("nodes: 1"),
            "and the plane reaches the page it is alone on: {}",
            report.to_text()
        );
    }

    /// One length-prefixed INIT naming `zid`.
    pub(crate) fn framed_init(zid: &[u8]) -> Vec<u8> {
        let wire = init_wire(zid);
        let mut out = (wire.len() as u16).to_le_bytes().to_vec();
        out.extend_from_slice(&wire);
        out
    }

    /// R2457 (open-debt item 702) — the SAME INIT without the length prefix,
    /// which is what a datagram link carries.
    ///
    /// `pub(crate)` on the precedent this module's header states: the session
    /// grouping's acceptance in `crate::agg` needs a capture where two flows
    /// carry the same pair of zids, and a second hand-laid INIT layout there is
    /// the copy that drifts. This one is pinned against the real decoder by the
    /// tests above.
    pub(crate) fn init_wire(zid: &[u8]) -> Vec<u8> {
        let mut wire = alloc::vec![
            wz_session_core::wire_const::T_MID_INIT,
            0x09,
            (((zid.len() as u8) - 1) << 4) | 0x02,
        ];
        wire.extend_from_slice(zid);
        wire
    }

    fn join_message(zid: &[u8]) -> Vec<u8> {
        let mut wire = alloc::vec![
            wz_session_core::wire_const::T_MID_JOIN,
            0x09,
            (((zid.len() as u8) - 1) << 4) | 0x02,
        ];
        wire.extend_from_slice(zid);
        // lease, next_sn reliable / best-effort: one-byte VLE each.
        wire.extend_from_slice(&[0x0A, 0x00, 0x00]);
        wire
    }

    /// R2456 (open-debt item 701) — THE ACCEPTANCE, and it is the consumer's
    /// own derivation rather than this round's.
    ///
    /// # Why "the key is there" is not the test
    ///
    /// The report that asked for [`ObservedNode::last_anchor`] wrote the
    /// acceptance out and said why, and the why is the part that matters: a
    /// build that pinned EVERY node's last anchor to the newest anchor in the
    /// capture satisfies "the key is present and is a plausible number", and
    /// that build is WORSE than the one with no key at all, because its
    /// document reads "everyone is still here". This workspace has paid for the
    /// cousin of that repeatedly under the name "a population of zero reports
    /// green"; here the population is fine and the ORACLE is what would be
    /// vacuous.
    ///
    /// So the claim under test is a MOVEMENT: while the census goes on growing,
    /// the anchor of a node that stopped being named must STOP.
    ///
    /// # The three numbers, and what each one rules out
    ///
    /// `0xA1` is named at anchors 0 and 1 and then never again; `0xB2` is named
    /// at 2, 3 and 4. So `A.last_anchor` must be 1, and each of the other two
    /// values it could plausibly have is a different defect:
    ///
    /// * `0` — the field is `first_anchor` under a second name, which is the
    ///   "nothing was actually recorded" build;
    /// * `4` — every node is pinned to the newest anchor, which is the build
    ///   the report named as worse than absence.
    ///
    /// A is named TWICE on purpose. With one appearance, `first` and `last`
    /// coincide and the first defect above would pass.
    #[test]
    fn a_node_that_stopped_appearing_keeps_the_anchor_it_stopped_at() {
        let mut d = Dissection::new();
        // One multicast flow, five packets. A announces itself twice and goes
        // quiet; B goes on announcing itself, so the census keeps growing.
        for (packet, zid) in [(0usize, 0xA1u8), (1, 0xA1), (2, 0xB2), (3, 0xB2), (4, 0xB2)] {
            d.push_packet(
                LINKTYPE_ETHERNET,
                packet,
                &udp_packet(
                    [10, 0, 0, 1],
                    7447,
                    [224, 0, 0, 224],
                    7447,
                    &join_message(&[zid; 4]),
                ),
            );
        }
        d.finish();

        let census = nodes(&d);
        let a = census.node(&[0xA1; 4]).expect("A named itself");
        let b = census.node(&[0xB2; 4]).expect("B named itself");
        // The census DID go on growing after A fell silent. Without this the
        // assertion below would hold on a capture where nothing happened after
        // A's last message, and would be testing arithmetic rather than the
        // property.
        assert!(
            b.last_anchor > a.last_anchor,
            "the fixture must keep growing after A stops: {a:?} {b:?}"
        );
        assert_eq!(
            a.first_anchor, 0,
            "A was first named by the capture's first packet: {a:?}"
        );
        assert_eq!(
            a.last_anchor, 1,
            "A's anchor must STOP where A stopped: 0 would mean nothing was \
             recorded, {} would mean every node is pinned to the newest \
             anchor and the document claims everyone is still here: {a:?}",
            b.last_anchor
        );
        assert_eq!(b.last_anchor, 4, "B's anchor must still be moving: {b:?}");
        // And the pair is over ONE space, so it is an interval a consumer may
        // subtract. The mixed case is the next test.
        assert!(a.anchors_exact && b.anchors_exact, "{a:?} {b:?}");
    }

    /// R2456 (open-debt item 701) — the reporter's OPEN QUESTION, answered by
    /// measurement: a node's interval can be inexact, exactly as a keyexpr
    /// row's can, so the node plane needs the flag too.
    ///
    /// The report asked whether an `anchors_exact` node edition was needed and
    /// asked for an answer rather than a guess. It is needed, and this is the
    /// capture that shows why: one zid names itself both on a multicast UDP
    /// flow, where an anchor is a capture-global packet index, and inside a TCP
    /// stream, where it is a byte offset in that stream's direction. Those two
    /// numbers cannot bound one interval, and a pair reported as though they
    /// could would be a span over nothing — the same defect the throughput row
    /// has carried the flag for since R311y918.
    ///
    /// The CONTROL is the test above: an ordinary single-space node reports
    /// `true`, so this flag is not hardwired to the answer that makes this
    /// assertion pass.
    #[test]
    fn a_node_named_in_two_coordinate_spaces_says_its_pair_is_not_an_interval() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet(
                [10, 0, 0, 1],
                7447,
                [224, 0, 0, 224],
                7447,
                &join_message(&[0xA1; 4]),
            ),
        );
        // The SAME zid, inside a TCP stream. `stream_offset` is a byte offset
        // here and a packet index above.
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &tcp_packet(1000, &framed_init(&[0xA1; 4])),
        );
        d.finish();

        let a = census_of(&d, &[0xA1; 4]);
        assert!(
            !a.anchors_exact,
            "the two anchors are in different spaces, so the pair spans \
             nothing and the node must say so: {a:?}"
        );
    }

    /// R2456 — and the DOCUMENT carries it, which is the surface a consumer
    /// actually reads.
    ///
    /// Separate from the two above because they judge the census type and this
    /// judges the emitted JSON. The rendering is where item 701 was reported
    /// from, and this workspace has twice had a field that was right in the
    /// struct and wrong on the way out.
    #[test]
    fn a_stopped_nodes_anchor_is_frozen_in_the_document_too() {
        let mut d = Dissection::new();
        for (packet, zid) in [(0usize, 0xA1u8), (1, 0xA1), (2, 0xB2), (3, 0xB2)] {
            d.push_packet(
                LINKTYPE_ETHERNET,
                packet,
                &udp_packet(
                    [10, 0, 0, 1],
                    7447,
                    [224, 0, 0, 224],
                    7447,
                    &join_message(&[zid; 4]),
                ),
            );
        }
        d.finish();

        let json = crate::census_json::nodes_json(&nodes(&d));
        // BY VALUE and by adjacency, so a document that emitted the key with
        // the newest anchor in it fails here rather than passing on the key's
        // presence.
        assert!(
            json.contains("\"first_anchor\":0,\"last_anchor\":1,\"anchors_exact\":true"),
            "A stopped at anchor 1 and the document must say so: {json}"
        );
        assert!(
            json.contains("\"first_anchor\":2,\"last_anchor\":3,\"anchors_exact\":true"),
            "B was still being named at anchor 3: {json}"
        );
    }

    /// A SCOUT built by the SCOUT codec: naming `zid`, or declining to when
    /// `None`. The zid is optional on the wire (the `I` bit), and a scout that
    /// leaves it out is a node asking without saying who it is.
    fn scout_wire(zid: Option<&[u8]>) -> Vec<u8> {
        let mut scout = wz_codecs::scout::Scout::new();
        scout.version = 0x09;
        scout.set_what(0x03);
        if let Some(z) = zid {
            scout.set_i(true);
            scout.set_zid_len_m1((z.len() - 1) as u8);
            scout.zid = Some(wz_codecs::Bytes::try_from(z).unwrap()).into();
        }
        let mut wire = alloc::vec![wz_session_core::wire_const::S_MID_SCOUT];
        wire.extend_from_slice(&scout.encode_to_vec());
        wire
    }

    /// A HELLO built by the HELLO codec: naming `zid` and advertising every
    /// locator in `locators`. With none, the bare answer a locator-less node
    /// gives, whose `L` flag is clear.
    fn hello_wire(zid: &[u8], locators: &[&str]) -> Vec<u8> {
        use wz_session_core::codec_owned::{owned_bytes, owned_string};
        let owned: wz_codecs::hello::HelloOwned<wz_codecs::Heap> = wz_codecs::hello::HelloOwned {
            version: 0x09,
            cbyte: (((zid.len() as u8) - 1) << 4) | 0x01,
            zid: owned_bytes(zid).expect("zid"),
            num_locators: (!locators.is_empty())
                .then_some(locators.len() as u64)
                .into(),
            locators: (!locators.is_empty())
                .then(|| {
                    wz_session_core::held_list::held(
                        locators
                            .iter()
                            .map(|l| wz_codecs::locator::LocatorOwned {
                                locator_len: l.len() as u64,
                                locator: owned_string(l).expect("locator"),
                            })
                            .collect::<Vec<_>>(),
                    )
                    .expect("within the bound")
                })
                .into(),
        };
        let l = u8::from(!locators.is_empty());
        let body = owned
            .try_as_borrowed()
            .expect("borrowed projection")
            .encode_to_vec();
        let mut header = wz_session_core::wire_const::S_MID_HELLO;
        if l != 0 {
            header |= wz_session_core::wire_const::FLAG_S_HELLO_L;
        }
        let mut wire = alloc::vec![header];
        wire.extend_from_slice(&body);
        wire
    }

    /// The datagram flow between two endpoints, whichever of them sorts low.
    fn flow_of(d: &Dissection, a: (&[u8], u32), b: (&[u8], u32)) -> FlowKey {
        d.datagram_flows()
            .iter()
            .map(|f| f.flow)
            .find(|f| {
                let ends = |x: (&[u8], u32), y: (&[u8], u32)| {
                    f.low.addr() == x.0
                        && f.low.port == x.1
                        && f.high.addr() == y.0
                        && f.high.port == y.1
                };
                ends(a, b) || ends(b, a)
            })
            .expect("the capture holds a datagram flow between these endpoints")
    }

    /// The index of the node that carries `zid`.
    fn index_of(census: &NodeCensus, zid: &[u8]) -> usize {
        census
            .nodes()
            .iter()
            .position(|n| n.zid == zid)
            .unwrap_or_else(|| panic!("the capture must name {zid:?}: {:?}", census.nodes()))
    }

    /// THE CLAIM THIS PLANE WAS MISSING: a Scout and a Hello each say which end
    /// of their flow their sender sat at, and the receiving end is not said.
    ///
    /// The capture is the consumer's shape: a Scout from `:7446` to the group,
    /// and a Hello from another port on the SAME host to `:7446`. The Hello's
    /// flow has one address on both ends, so only the port can order it, and the
    /// sender is the HIGH end (`:42043 > :7446`). The Scout's sender is the LOW
    /// end of its flow (a unicast host sorts below the group). One word for both
    /// would pass either flow alone, which is why the two are asserted together.
    ///
    /// The list is compared WHOLE: two rows, for the two senders. A row for the
    /// group or for the asker the Hello answered would be a guess at a receiver
    /// the messages do not name, and would make the list longer than two.
    #[test]
    fn a_scout_and_a_hello_seat_their_senders_at_the_end_each_was_sent_from() {
        let host = [192, 168, 1, 5];
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet(host, 7446, SCOUT_GROUP, 7446, &scout_wire(Some(&[0x11; 4]))),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &udp_packet(host, 42043, host, 7446, &hello_wire(&[0x22; 4], &[])),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.nodes().len(), 2, "{:?}", census.nodes());
        let scout_flow = flow_of(&d, (&host, 7446), (&SCOUT_GROUP, 7446));
        let hello_flow = flow_of(&d, (&host, 7446), (&host, 42043));
        assert_eq!(
            census.ends(),
            &[
                ObservedEnd {
                    node: index_of(&census, &[0x11; 4]),
                    end: FlowEnd::Low,
                    flow: scout_flow,
                },
                ObservedEnd {
                    node: index_of(&census, &[0x22; 4]),
                    end: FlowEnd::High,
                    flow: hello_flow,
                },
            ],
            "the scout's sender is the low end of its flow and the hello's the \
             high end of its own; no receiver is seated"
        );
        assert!(census.links().is_empty(), "a datagram flow makes no link");
    }

    /// A SCOUT that declines to be named has no node to seat, and the ONE bit
    /// that differs between this capture and the one that seats is the `I` flag.
    #[test]
    fn a_scout_that_leaves_its_zid_out_seats_nobody() {
        let ask = |zid: Option<&[u8]>| {
            let mut d = Dissection::new();
            d.push_packet(
                LINKTYPE_ETHERNET,
                0,
                &udp_packet([192, 168, 1, 5], 43210, SCOUT_GROUP, 7446, &scout_wire(zid)),
            );
            d.finish();
            nodes(&d)
        };
        let anonymous = ask(None);
        assert!(
            anonymous.nodes().is_empty() && anonymous.ends().is_empty(),
            "an asker that did not say who it is names no node: {:?}",
            anonymous.ends()
        );
        let named = ask(Some(&[0x33; 4]));
        assert_eq!(
            named.ends().len(),
            1,
            "the control differs by the zid alone and must seat: {:?}",
            named.ends()
        );
    }

    /// A HELLO's locator list is what the node ADVERTISES; where it SENT from is
    /// the flow's. Three locators are one sender at one end, not three rows, and
    /// none of the advertised addresses becomes an end of any flow.
    #[test]
    fn a_hello_with_several_locators_seats_its_sender_once() {
        let asker = [192, 168, 1, 5];
        let responder = [192, 168, 1, 9];
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet(
                asker,
                43210,
                SCOUT_GROUP,
                7446,
                &scout_wire(Some(&[0x44; 4])),
            ),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &udp_packet(
                responder,
                7447,
                asker,
                43210,
                &hello_wire(
                    &[0x55; 4],
                    &[
                        "udp/10.1.1.1:7447",
                        "tcp/10.1.1.1:7447",
                        "tcp/172.16.0.9:7447",
                    ],
                ),
            ),
        );
        d.finish();

        let census = nodes(&d);
        let responder_node = index_of(&census, &[0x55; 4]);
        assert_eq!(census.nodes()[responder_node].locators.len(), 3);
        let seats: Vec<&ObservedEnd> = census
            .ends()
            .iter()
            .filter(|e| e.node == responder_node)
            .collect();
        assert_eq!(
            seats,
            [&ObservedEnd {
                node: responder_node,
                end: FlowEnd::High,
                flow: flow_of(&d, (&asker, 43210), (&responder, 7447)),
            }],
            "one sender, one end, whatever it advertises"
        );
    }

    /// The IPv6 flow orders its ends by sixteen bytes and not four, and the end
    /// still comes from the direction the datagram travelled.
    #[test]
    fn an_ipv6_discovery_flow_seats_its_sender_at_the_end_it_was_sent_from() {
        use crate::datagram_tests::udp_packet_v6;
        let mut asker = [0u8; 16];
        asker[0] = 0xFE;
        asker[1] = 0x80;
        asker[15] = 0x05;
        let mut responder = asker;
        responder[15] = 0x09;
        let mut group = [0u8; 16];
        group[0] = 0xFF;
        group[1] = 0x02;
        group[15] = 0x24;
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet_v6(asker, 43210, group, 7446, &scout_wire(Some(&[0x66; 4]))),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &udp_packet_v6(responder, 7447, asker, 43210, &hello_wire(&[0x77; 4], &[])),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(
            census.ends(),
            &[
                ObservedEnd {
                    node: index_of(&census, &[0x66; 4]),
                    end: FlowEnd::Low,
                    flow: flow_of(&d, (&asker, 43210), (&group, 7446)),
                },
                ObservedEnd {
                    node: index_of(&census, &[0x77; 4]),
                    end: FlowEnd::High,
                    flow: flow_of(&d, (&asker, 43210), (&responder, 7447)),
                },
            ],
            "{:?}",
            census.ends()
        );
    }

    /// A FLOW SEEN FROM BOTH DIRECTIONS CAN OCCUR, and each sender sits at its
    /// own end of it.
    ///
    /// Two hosts that both scout, and each answer the other's scout: the answers
    /// travel on ONE flow, the lower host's from the low end and the higher
    /// host's from the high end. Each end therefore holds a different node, and
    /// the same node that scouted the group sits at the other end of its own
    /// scouting flow. Nothing in the census treats the second answer as a
    /// correction of the first: `links` keeps the latest zid per direction
    /// because a handshake is one session, and these are announcements.
    #[test]
    fn a_flow_seen_from_both_directions_seats_each_sender_at_its_own_end() {
        let low_host = [192, 168, 1, 5];
        let high_host = [192, 168, 1, 9];
        let mut d = Dissection::new();
        // Both ask first, so each answer is read as an answer (the HELLO and the
        // transport OPEN share a MID; see `Dissection::datagram_namespace`).
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet(
                low_host,
                43210,
                SCOUT_GROUP,
                7446,
                &scout_wire(Some(&[0x01; 4])),
            ),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &udp_packet(
                high_host,
                7447,
                SCOUT_GROUP,
                7446,
                &scout_wire(Some(&[0x02; 4])),
            ),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            2,
            &udp_packet(
                high_host,
                7447,
                low_host,
                43210,
                &hello_wire(&[0x02; 4], &[]),
            ),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            3,
            &udp_packet(
                low_host,
                43210,
                high_host,
                7447,
                &hello_wire(&[0x01; 4], &[]),
            ),
        );
        d.finish();

        let census = nodes(&d);
        let (low_node, high_node) = (index_of(&census, &[0x01; 4]), index_of(&census, &[0x02; 4]));
        let answers = flow_of(&d, (&low_host, 43210), (&high_host, 7447));
        let on_answers: Vec<(usize, FlowEnd)> = census
            .ends()
            .iter()
            .filter(|e| e.flow == answers)
            .map(|e| (e.node, e.end))
            .collect();
        assert_eq!(
            on_answers,
            [(high_node, FlowEnd::High), (low_node, FlowEnd::Low)],
            "the answers' flow holds both senders, each at its own end, in the \
             order the answers arrived: {:?}",
            census.ends()
        );
        assert_eq!(
            census.ends().len(),
            4,
            "and the two scouting flows: {:?}",
            census.ends()
        );
    }

    /// The same sender announcing again at the same end is ONE row; the same
    /// sender on another flow is another. The ledger is of (node, end, flow).
    #[test]
    fn a_sender_that_repeats_itself_is_one_row_per_end_of_each_flow() {
        let host = [192, 168, 1, 5];
        let mut d = Dissection::new();
        for (i, port) in [43210u16, 43210, 43211].into_iter().enumerate() {
            d.push_packet(
                LINKTYPE_ETHERNET,
                i,
                &udp_packet(host, port, SCOUT_GROUP, 7446, &scout_wire(Some(&[0x88; 4]))),
            );
        }
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.nodes().len(), 1);
        assert_eq!(
            census.ends().len(),
            2,
            "three scouts from two sockets are two flows: {:?}",
            census.ends()
        );
    }

    /// A NODE MEMORY READS EACH SCOUTING MESSAGE ONCE, AND ITS CENSUS IS THE ONE
    /// A FRESH FOLD WRITES. Two hosts scout the group and answer each other, so
    /// the scouting lists of three flows grow in turn and the answers' flow
    /// seats both ends; at every step the memory's nodes and ends are those of
    /// [`nodes`] over the same capture, a node's locators and evidence included.
    #[test]
    fn a_node_memory_reads_each_scouting_message_once_and_equals_a_fresh_census() {
        let low_host = [192, 168, 1, 5];
        let high_host = [192, 168, 1, 9];
        let one = ["udp/192.168.1.9:7447"];
        let two = ["udp/192.168.1.9:7447", "tcp/192.168.1.9:7447"];
        let packets = [
            udp_packet(
                low_host,
                43210,
                SCOUT_GROUP,
                7446,
                &scout_wire(Some(&[0x01; 4])),
            ),
            udp_packet(
                high_host,
                7447,
                SCOUT_GROUP,
                7446,
                &scout_wire(Some(&[0x02; 4])),
            ),
            udp_packet(
                high_host,
                7447,
                low_host,
                43210,
                &hello_wire(&[0x02; 4], &one),
            ),
            udp_packet(
                low_host,
                43210,
                high_host,
                7447,
                &hello_wire(&[0x01; 4], &[]),
            ),
            udp_packet(
                low_host,
                43210,
                SCOUT_GROUP,
                7446,
                &scout_wire(Some(&[0x01; 4])),
            ),
            udp_packet(
                high_host,
                7447,
                low_host,
                43210,
                &hello_wire(&[0x02; 4], &two),
            ),
        ];
        let mut d = Dissection::new();
        let mut memory = NodeMemory::new();
        for (i, packet) in packets.iter().enumerate() {
            d.push_packet(LINKTYPE_ETHERNET, i, packet);
            let (kept, fresh) = (memory.nodes(&d), nodes(&d));
            assert_eq!(kept.nodes(), fresh.nodes(), "nodes after packet {i}");
            assert_eq!(kept.ends(), fresh.ends(), "ends after packet {i}");
        }
        assert_eq!(
            memory.stats().scouting_folded,
            packets.len() as u64,
            "each scouting message is read once"
        );
        let census = memory.nodes(&d);
        let high = &census.nodes()[index_of(&census, &[0x02; 4])];
        assert_eq!(high.locators, two, "{high:?}");
        assert_eq!(
            (high.evidence.scout, high.evidence.hello),
            (1, 2),
            "{high:?}"
        );
        assert_eq!(census.ends().len(), 4, "{:?}", census.ends());
    }

    /// A NODE MEMORY GOES ON ACROSS EVERY HANDSHAKE AND STILL EQUALS A FRESH
    /// CENSUS: traffic credited to nobody until its flow's INITs arrive and then
    /// to the nodes they name, a flow that says who it is after a later flow did
    /// (its nodes numbered first), and a direction handshaken again by another
    /// node (its bytes and its link move to that node). At every step the memory's
    /// census is the fresh one, and it began once and folded each message once.
    #[test]
    fn a_node_memory_goes_on_across_every_handshake_and_equals_a_fresh_census() {
        use crate::datagram_tests::{frame_carrying, push, sender_space};
        let (low, high) = ([10, 0, 0, 1], [10, 0, 0, 2]);
        let data = frame_carrying(&push(sender_space(0, Some("demo/a")), &[7u8; 16]));
        let wires: [(u16, bool, Vec<u8>); 9] = [
            (40000, true, data.clone()),
            (40000, false, data.clone()),
            (41000, true, init_wire(&[0xD4; 4])),
            (41000, false, init_wire(&[0xE5; 4])),
            (40000, true, init_wire(&[0xA1; 4])),
            (40000, false, init_wire(&[0xB2; 4])),
            (40000, true, data.clone()),
            (40000, true, init_wire(&[0xC3; 4])),
            (41000, false, data),
        ];
        let mut d = Dissection::new();
        let mut memory = NodeMemory::new();
        for (i, (sport, from_low, wire)) in wires.iter().enumerate() {
            let packet = if *from_low {
                udp_packet(low, *sport, high, 7447, wire)
            } else {
                udp_packet(high, 7447, low, *sport, wire)
            };
            d.push_packet(LINKTYPE_ETHERNET, i, &packet);
            assert_eq!(memory.nodes(&d), nodes(&d), "the census after packet {i}");
        }
        let held: u64 = d.message_lists().map(|(_, f)| f.len() as u64).sum();
        let stats = memory.stats();
        assert_eq!(
            (stats.restarts, stats.messages_folded),
            (1, held),
            "began once and folded each message once: {stats:?}"
        );
        let census = nodes(&d);
        assert_eq!(
            census.nodes()[0].zid,
            [0xA1; 4],
            "the earlier list's nodes come first"
        );
        assert_eq!(
            (
                census.unattributed_bytes() == 0,
                census.attributed_bytes() > 0
            ),
            (true, true),
            "every byte is credited by the ends its flow settled: {census:?}"
        );
        let (c, b) = (index_of(&census, &[0xC3; 4]), index_of(&census, &[0xB2; 4]));
        assert!(
            census.links().iter().any(|l| (l.a, l.b) == (c, b)),
            "the direction handshaken again links its new node: {:?}",
            census.links()
        );
    }

    /// A SCOUTING LIST TRIMMED AT ITS FRONT IS READ AGAIN OVER WHAT IT HOLDS: the
    /// census of what is held names only the scouts the ceiling kept, and the
    /// memory's says the same at every step instead of naming a scout the list
    /// gave up.
    #[test]
    fn a_trimmed_scouting_list_is_read_again_and_still_equals() {
        let limits = crate::DissectionLimits {
            frames_per_flow: Some(2),
            ..crate::DissectionLimits::default()
        };
        let mut d = Dissection::with_limits(limits);
        let mut memory = NodeMemory::new();
        let host = [192, 168, 1, 5];
        for i in 0..5u8 {
            let wire = scout_wire(Some(&[0x10 + i; 4]));
            d.push_packet(
                LINKTYPE_ETHERNET,
                usize::from(i),
                &udp_packet(host, 43210, SCOUT_GROUP, 7446, &wire),
            );
            let (kept, fresh) = (memory.nodes(&d), nodes(&d));
            assert_eq!(kept.nodes(), fresh.nodes(), "nodes after scout {i}");
            assert_eq!(kept.ends(), fresh.ends(), "ends after scout {i}");
        }
        let census = memory.nodes(&d);
        assert_eq!(census.nodes().len(), 2, "{:?}", census.nodes());
        assert!(
            memory.stats().scouting_folded > 5,
            "a trimmed list is read again: {:?}",
            memory.stats()
        );
    }

    /// A multicast JOIN names its sender, so its sender is seated; the group it
    /// announced to is not, and a Join whose sender sorts ABOVE the group is the
    /// high end.
    ///
    /// No deployed host sorts above the IPv4 multicast range, so the second
    /// packet uses an address from the reserved block purely to reach the arm in
    /// which the direction is `b`: the library orders ends by address bytes and
    /// does not know what a routable address is. Without it, an always-`low`
    /// Join path would pass.
    #[test]
    fn a_multicast_join_seats_its_sender_and_never_the_group() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet(
                [10, 0, 0, 1],
                7447,
                [224, 0, 0, 224],
                7447,
                &join_message(&[0xC3; 4]),
            ),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &udp_packet(
                [240, 0, 0, 1],
                7447,
                [224, 0, 0, 224],
                7447,
                &join_message(&[0xD4; 4]),
            ),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(
            census.ends(),
            &[
                ObservedEnd {
                    node: index_of(&census, &[0xC3; 4]),
                    end: FlowEnd::Low,
                    flow: flow_of(&d, (&[10, 0, 0, 1], 7447), (&[224, 0, 0, 224], 7447)),
                },
                ObservedEnd {
                    node: index_of(&census, &[0xD4; 4]),
                    end: FlowEnd::High,
                    flow: flow_of(&d, (&[240, 0, 0, 1], 7447), (&[224, 0, 0, 224], 7447)),
                },
            ],
            "{:?}",
            census.ends()
        );
    }

    /// A JOIN on a raweth link seats its sender at the MAC it came from. The
    /// ends of that flow are six-byte addresses with no ports, and the rule is
    /// the same one: the half sent from the lower endpoint is `a`, its sender
    /// the low end. The builder's source MAC (`30:03:..`) sorts below its
    /// destination (`aa:bb:..`).
    #[test]
    fn a_join_on_a_raweth_link_seats_its_sender_at_the_mac_it_came_from() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &raweth_packet(&join_message(&[0xE5; 4])),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.ends().len(), 1, "{:?}", census.ends());
        assert_eq!(census.ends()[0].end, FlowEnd::Low, "{:?}", census.ends());
        assert_eq!(census.ends()[0].flow.link(), crate::link::LinkKind::RawEth);
    }

    /// THE CONTROL: a unicast handshake seats nothing and its link reads as it
    /// always did. `ends` is emitted, and empty.
    #[test]
    fn a_handshake_makes_a_link_and_no_end() {
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &tcp_packet(1000, &framed_init(&[0xA1; 4])),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(2000, &framed_init(&[0xB2; 4])),
        );
        d.finish();

        let census = nodes(&d);
        assert_eq!(census.links().len(), 1, "{:?}", census.links());
        assert!(census.ends().is_empty(), "{:?}", census.ends());
        let json = crate::census_json::nodes_json(&census);
        assert!(
            json.contains("}}],\"ends\":[],\"attributed_bytes\":"),
            "the array is structural and the links before it are as they were: {json}"
        );
    }

    /// The three roles the handshake `cbyte` can carry, as the builder's word,
    /// the raw 2-bit code the census states, and the name the report prints.
    const ROLES: [(&str, u8, &str); 3] = [
        ("router", 0, "router"),
        ("peer", 1, "peer"),
        ("client", 2, "client"),
    ];

    /// A zid of `len` distinct non-zero bytes, so the zid length (the high
    /// nibble of the `cbyte`) is exercised at every width the wire holds.
    fn zid_of_len(len: usize) -> Vec<u8> {
        (0..len).map(|i| 0x10 + i as u8).collect()
    }

    /// One INIT (`ack` false) or INIT-ack naming `zid` in `role`, over a
    /// stream, written by the codec's own encoder and its own `cbyte` setters
    /// so the layout is the codec's and not a reading of it. (The `dissect`
    /// builder door is feature-gated; this census test is not.)
    fn built_init(ack: bool, role: u8, zid: &[u8]) -> Vec<u8> {
        let cookie: &[u8] = &[0xAA, 0xBB];
        let mut body = wz_codecs::init_body::InitBody {
            version: 0x09,
            zid: wz_codecs::Bytes::try_from(zid).unwrap(),
            cookie_len: ack.then_some(cookie.len() as u64).into(),
            cookie: ack
                .then(|| wz_codecs::Bytes::try_from(cookie).unwrap())
                .into(),
            ..Default::default()
        };
        body.set_whatami(role);
        body.set_zid_len_m1(zid.len() as u8 - 1);
        let mut wire = alloc::vec![if ack {
            wz_session_core::wire_const::T_MID_INIT | wz_session_core::wire_const::FLAG_T_INIT_A
        } else {
            wz_session_core::wire_const::T_MID_INIT
        }];
        wire.extend_from_slice(&body.encode_to_vec());
        let mut framed = (wire.len() as u16).to_le_bytes().to_vec();
        framed.extend_from_slice(&wire);
        framed
    }

    /// One JOIN naming `zid` in `role`, written by the codec's own encoder and
    /// its own `cbyte` setters, so the layout is the codec's and not a reading
    /// of it.
    fn built_join(role: u8, zid: &[u8]) -> Vec<u8> {
        let mut join = wz_codecs::join::Join {
            version: 0x09,
            zid: wz_codecs::Bytes::try_from(zid).unwrap(),
            lease: 10,
            ..Default::default()
        };
        join.set_whatami(role);
        join.set_zid_len_m1(zid.len() as u8 - 1);
        let mut wire = alloc::vec![wz_session_core::wire_const::T_MID_JOIN];
        wire.extend_from_slice(&join.encode_to_vec());
        wire
    }

    /// Every census surface that states the role must state the role the
    /// capture named, and all of them read the same node.
    fn assert_role_stated(d: &Dissection, zid: &[u8], code: u8, name: &str, what: &str) {
        let census = nodes(d);
        assert_eq!(census.nodes().len(), 1, "{what}: {:?}", census.nodes());
        assert_eq!(
            census.node(zid).and_then(|n| n.whatami),
            Some(code),
            "{what}: the census struct must carry the raw 2-bit role"
        );
        let json = crate::census_json::nodes_json(&census);
        assert!(
            json.contains(&alloc::format!("\"whatami\":{code},")),
            "{what}: the census document must say whatami {code}: {json}"
        );
        let report = crate::report::CaptureReport::of(d).with_nodes(&census);
        assert!(
            report
                .to_json()
                .contains(&alloc::format!("\"whatami\":\"{name}\"")),
            "{what}: the report document must name the role {name}: {}",
            report.to_json()
        );
        assert!(
            report.to_text().contains(&alloc::format!("role {name} --")),
            "{what}: the report text must name the role {name}: {}",
            report.to_text()
        );
    }

    /// THE ROLE A HANDSHAKE NAMES IS THE ROLE THE CENSUS STATES: INIT, INIT-ack
    /// and JOIN, all three roles, every zid length.
    ///
    /// # Why nothing caught the shift before
    ///
    /// The census read `(cbyte >> 1) & 0x03` where the codec's two-bit role is
    /// `cbyte & 0x03` (upstream's `flags & 0b11`, with the zid length minus one
    /// in the top nibble). No test asserted `nodes[].whatami` for an INIT or a
    /// JOIN at all: the fixtures in this module hand-lay a `cbyte` of
    /// `(len - 1) << 4 | 0x02`, which the shift read as a PEER, and nobody
    /// looked at the value. A fixture with a one-byte zid and a router would
    /// have read 0 under either mask, which is how a router passed by accident;
    /// a peer read 0 and a client read 1, and they were wrong only for a
    /// capture that named one.
    ///
    /// # What this sweep rules out
    ///
    /// Each of the three roles, so a mask that is right for one is caught by the
    /// other two; each of sixteen zid lengths, so the high nibble is non-zero
    /// for fifteen of them and a mask that lets it leak into the role is caught;
    /// and INIT-syn, INIT-ack and JOIN, which reach the census through two
    /// different arms of one function.
    #[test]
    fn the_role_a_handshake_names_is_the_role_the_census_states() {
        for (word, code, name) in ROLES {
            for len in 1..=16usize {
                let zid = zid_of_len(len);
                for (message, ack) in [("init_syn", false), ("init_ack", true)] {
                    let mut d = Dissection::new();
                    d.push_packet(
                        LINKTYPE_ETHERNET,
                        0,
                        &tcp_packet(1000, &built_init(ack, code, &zid)),
                    );
                    d.finish();
                    assert_role_stated(
                        &d,
                        &zid,
                        code,
                        name,
                        &alloc::format!("{message} {word} zid {len} bytes"),
                    );
                }
                let mut d = Dissection::new();
                d.push_packet(
                    LINKTYPE_ETHERNET,
                    0,
                    &udp_packet(
                        [10, 0, 0, 1],
                        7447,
                        [224, 0, 0, 224],
                        7447,
                        &built_join(code, &zid),
                    ),
                );
                d.finish();
                assert_role_stated(
                    &d,
                    &zid,
                    code,
                    name,
                    &alloc::format!("join {word} zid {len} bytes"),
                );
            }
        }
    }

    /// The one node this capture named, by zid.
    fn census_of(d: &Dissection, zid: &[u8]) -> ObservedNode {
        let census = nodes(d);
        census
            .node(zid)
            .unwrap_or_else(|| panic!("the capture must name {zid:?}: {:?}", census.nodes()))
            .clone()
    }
}
