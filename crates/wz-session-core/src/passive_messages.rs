// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y723 (§1.1f) — the one type decoded transport messages are held in.
//!
//! # Where this lives, and why it moved (R311y752, carry N12)
//!
//! It was `wz-capture::messages` until R311y752, one layer above everything it
//! is made of: a [`MessageList`] is a list of [`crate::passive::PassiveFrame`],
//! and [`DroppedFrameCensus`] counts them by the kinds of
//! [`crate::inbound::InboundFrame`].
//! Not one line of it named a capture type — the pcap reading, the flow table
//! and the TLS half were never involved — so a consumer that wanted to census
//! decoded messages had to take the capture crate to name the type they come
//! in.
//!
//! The list and the census moved TOGETHER, and that is the load-bearing part rather
//! than a tidiness: the census's buckets are private to this module, and
//! [`MessageList::discard_oldest`] is what moves them.
//!
//! Cross-crate references in these docs are PROSE, not intra-doc links: the
//! census planes are in `wz-capture`, which depends on this crate and not the
//! other way round, so a link would name a crate this one must not know.
//!
//! # What this replaces, and why a type rather than a wider check
//!
//! Four census planes walk one enumeration (`Dissection::message_lists` in
//! `wz-capture`,
//! R311y721) and a gate reds when a `Vec<PassiveFrame>` field is outside it
//! (R311y722). Asked what that gate could not see, the honest answer was two
//! things, and the SECOND was the larger: the gate's population was a container
//! SHAPE, so `Vec<(SerialFrame, PassiveFrame)>` — which is exactly what the
//! serial list looked like one round earlier — matched nothing. A producer
//! wrapped in a tuple, an array or a map was invisible to it.
//!
//! Widening the regex would have chased shapes forever. This is the other
//! answer: make the population a NAME. A field that holds decoded messages says
//! `MessageList` somewhere in its declaration whatever it is wrapped in, so the
//! gate stops guessing at syntax and reads a type.
//!
//! # Why the API is shaped the way it is
//!
//! Readers get ROWS, not a slice, through [`Messages`]: the list read with the
//! bytes of the messages it keeps as index entries ([`MessageList::read`]), which
//! hands out [`Row`]s by position or walking, and each row's [`RowHead`] without
//! decoding it. Two rules hold, R311y713's and open-debt item 924's:
//!
//! - Nothing can GROW or SHRINK the list except through a method here: the row
//!   API has no `push`, no `extend` and no `remove`. That makes the accounting
//!   obligation a place in the type system rather than a paragraph a reader has
//!   to follow.
//! - Nothing outside this type learns how the rows are STORED. Until item 924
//!   the list was a slice behind `Deref`, which promised every reader one
//!   contiguous run; a list of hundreds of thousands of rows kept that promise
//!   by doubling one buffer and copying every row into each new one, and held up
//!   to half of it as capacity no row used. The rows sit in chunks (see
//!   `ChunkLog`), and a list whose units can be read again from their bytes keeps
//!   them as index entries and decodes a row when it is read (see `Store`).
//!
//! # A discard is a count
//!
//! [`MessageList::discard_oldest`] is handed the [`DroppedFrameCensus`] it counts
//! into, and nothing else moves one: a bound that drops a message and does not say
//! so is the defect `DissectionDrops` exists to prevent, and there is no call that
//! does the one without the other. [`MessageList::release_while`] is for messages
//! that are no loss. Both are one body, [`MessageList::let_go_rows`].

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::byte_log::{LentBytes, LogPlace, UnitLog, MASK_KEY_LEN};
use crate::chunk_log::{ChunkLog, Iter};
use crate::column_log::{ColumnLog, Kind};
use crate::inbound::{FrameKind, InboundFrame};
#[cfg(feature = "dissect")]
use crate::passive::BATCH_HEADER_COMPRESSION;
use crate::passive::{
    open_unit, redecode_unit_with, Anchor, Body, Direction, FlowContext, LinkHandshake,
    MessageFacts, OffsetSpace, PassiveFrame, ReadUnit, SnVerdict, StreamResync, UnitFacts,
    UnitInput,
};
#[cfg(feature = "reassembly")]
use crate::passive::{piece_at, FragmentFate};
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::IngestOutcome;
use crate::sorted_chunks::SortedChunks;
#[cfg(feature = "dissect")]
use crate::unit_front::{Reach, Short, Stands};
#[cfg(feature = "reassembly")]
use crate::unit_skeleton::bodies_of_batch;
use crate::unit_skeleton::{bodies_of_message, remainder, Skeleton};

#[cfg(feature = "dissect")]
mod last_payload;
#[cfg(feature = "dissect")]
pub use last_payload::LastPayload;

/// Decoded transport messages, in the order the observer produced them.
///
/// See the module doc: this is a wrapper type so that the population of "things
/// a census plane must be shown" is a NAME rather than a container shape, and
/// so that growth and removal have exactly one door each.
///
/// R2102 (open-debt item 524) — it holds a second field now, and having the one
/// door is what let it: [`MessageList::produced`] is maintained by `push` and
/// `append` and by nothing else, which is a claim only a type whose growth has
/// exactly one door can make.
#[derive(Debug, Default)]
pub struct MessageList {
    /// The rows, in chunks.
    ///
    /// R2109 (open-debt item 528) — taking the oldest is O(1): it was a `Vec`
    /// whose `remove(0)` moved the whole list per message discarded, and a live
    /// tap at its `frames_per_flow` ceiling paid list-length per incoming
    /// message (one 1400-byte packet cost 28.8 ms against 67 us uncapped).
    ///
    /// Open-debt item 924 — and growing is O(1) without copying what is held:
    /// one buffer that doubles copies every row into each new buffer and holds
    /// up to half of it unused, which on a replayed file of a million rows is
    /// hundreds of megabytes. See [`ChunkLog`].
    ///
    /// Open-debt item 924, step 4b — and a row whose unit can be read again
    /// from its bytes keeps no decoded frame at all. See [`Store`].
    rows: Store,
    /// R2102 (open-debt item 524) — messages EVER appended to this list, which
    /// is a different number from `len` the moment a bound bites.
    ///
    /// # Why a monotone total, and why it lives on the list
    ///
    /// A reader that consumes this list INCREMENTALLY — a live tap draining
    /// what has become decodable since it last looked — needs a watermark that
    /// says "I have taken the first N of this list". An INDEX into the held
    /// vector cannot be that watermark: [`MessageList::discard_oldest`] removes
    /// from the FRONT, so every trim silently renumbers every position behind
    /// it, and a consumer holding index 40 would re-deliver messages or skip
    /// them depending on which way the trim went.
    ///
    /// This counter is untouched by removal, so `produced - len` is the
    /// produced-index of the OLDEST message still here. A consumer compares its
    /// own watermark against that number and learns, exactly, how many messages
    /// were discarded out from under it — which is what
    /// [`DroppedFrameCensus`] says of the capture, one consumer over: a bound
    /// that takes something away from a reader and does not say so reports a
    /// floor as a total.
    ///
    /// It also tells a list APART from its successor. A flow evicted and then
    /// reopened under the same 5-tuple gets a fresh list whose `produced` is
    /// zero, and a watermark above zero is how a consumer knows the slot it was
    /// tracking is not the list now standing in it.
    produced: u64,
    /// The chain identities the messages this list has DISCARDED left behind:
    /// the fold [`ChainFold`] describes, run over every message that was
    /// removed from the front, in the order it was removed.
    ///
    /// # Why the list carries it
    ///
    /// A fragment chain's identity is a count of the chains that began before it
    /// in its list. Counted from the first message the list HOLDS, a front trim
    /// that takes the first message of a chain renumbers every chain after it,
    /// and a consumer that was handed an identity cannot keep it. Counted from
    /// the first message the list EVER held, the number is a fact about the
    /// list's history and a trim cannot move it. A trim is the one moment the
    /// message is still in hand, so it is the one place the fold can take it:
    /// a reader that begins its walk later starts from this state instead of
    /// from nothing, and numbers every chain as a reader that never missed a
    /// message would have.
    #[cfg(feature = "reassembly")]
    chain_prefix: ChainFold,
    /// What the chain fold made of each row it moved, decided as the row was
    /// appended (open-debt item 924, D9): a row's chain identity is a count of
    /// the chains that began before it in its list, which no reading of the row
    /// alone can recover, so it is a fact of the row like its SN verdict, kept
    /// for the few rows that have one. A reader that begins anywhere reads it
    /// here instead of folding the rows before.
    #[cfg(feature = "reassembly")]
    chains: ChainFacts,
    /// The bytes of each datagram unit the list keeps WHOLE, by the
    /// produced-index of its first row, with how many rows it holds: a unit of
    /// a capture's datagrams, or one a layer below framed in a stream (a
    /// WebSocket message), which come through different doors and are kept
    /// whole alike.
    ///
    /// A unit an entry cannot stand for (a record inadmissible on its link, a
    /// coordinate past an entry's fields) keeps its rows as decoded frames, and
    /// a frame does not carry the bytes it was read from. Those bytes are what
    /// a reader walks a row's tree from ([`Messages::unit_bytes`]), and the
    /// field document, which re-reads the packet, shows that tree all the same;
    /// without them every other reader of the row would answer a path about it
    /// `undecided` where the document shows the field. Such units are rare, so
    /// they are kept here, once a unit, and let go with their last row.
    whole_units: alloc::collections::BTreeMap<u64, (u64, alloc::boxed::Box<[u8]>)>,
    /// The rows kept as decoded frames that own a body, by produced-index, and
    /// the first row held of each of [`Self::whole_units`].
    whole_bodies: SortedChunks<u64, WholeBody>,
    /// What [`Self::whole_units`] and [`Self::whole_bodies`] hold of bodies.
    whole_body_bytes: usize,
    /// What the declarations of the frames of a list with no index hold
    /// ([`PassiveFrame::declared_heap`]); an index counts its own.
    declared_in_log: usize,
    /// The earliest instant among the rows held, kept as rows are appended and
    /// discarded, so [`Self::oldest_observed_ns`] reads no row but the one that
    /// carries it.
    oldest: crate::oldest_instant::OldestInstant,
}

/// Take the oldest of the rows kept as frames, whose declarations `declared`
/// counts.
fn pop_held(log: &mut ChunkLog<PassiveFrame>, declared: &mut usize) -> Option<PassiveFrame> {
    let frame = log.pop_front()?;
    *declared = declared.saturating_sub(frame.declared_heap());
    Some(frame)
}

/// The instant of the row at produced-index `produced` among `rows`, whose
/// oldest held row is at `first_produced`: read off its head, decoding nothing.
fn instant_in(rows: &Store, first_produced: u64, produced: u64) -> Option<u64> {
    let position = usize::try_from(produced.checked_sub(first_produced)?).ok()?;
    match rows {
        Store::Held(log) => log.get(position).and_then(|frame| frame.observed_at_ns),
        Store::Indexed(index) => index.head(position, first_produced)?.observed_at_ns,
    }
}

/// The chain fold over every message a list was ever appended, and what it made
/// of each row still held that it moved. See [`MessageList::chain_of`].
#[cfg(feature = "reassembly")]
#[derive(Debug, Default)]
struct ChainFacts {
    /// The fold as the last appended message left it.
    fold: ChainFold,
    /// By produced-index, what the fold made of every held row it moved; a row
    /// it did not move (no fragment, or no outcome) has none.
    rows: ChainRows,
    /// The chains that ended without closing, in the order they ended, each
    /// with the produced-index every row of it is below: kept while any of its
    /// rows is held, so the list of them is bounded by what the list holds.
    ended: EndedChains,
}

/// What the chain fold made of ONE fragment row: the router's outcome, the
/// identity of the chain it touched, where its bytes went in that chain's joined
/// buffer, and, for the fragment that aborted it, what the chain had staged.
#[cfg(feature = "reassembly")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainFact {
    /// What the router did with the fragment.
    pub outcome: IngestOutcome,
    /// The identity of the chain it touched; see [`ChainFold`].
    pub chain_id: Option<u64>,
    /// The fragment's sequence number, as it carried it.
    pub sn: u64,
    /// Where its bytes went, when the router staged them and the fold saw the
    /// chain from its first fragment; see [`Placed`]. Its index and offset are
    /// what the chain had staged before it.
    pub placed: Option<Placed>,
    /// On an `Aborted` row, the chain as it stood when this fragment ended it,
    /// when it had staged a fragment the fold saw; `None` on every other row. A
    /// fact of the chain, which its [`EndedChain`] carries and this repeats.
    pub held_at_abort: Option<ChainSoFar>,
}

/// Where a staged fragment's bytes sit in its chain's joined buffer.
///
/// The router stages a fragment's payload at the end of what the chain holds,
/// so the offset is the bytes the chain held before it and the index the
/// fragments it held before it: the same arithmetic the router does, over the
/// same fragments, in the same order.
#[cfg(feature = "reassembly")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Its place among the chain's staged fragments, from 0.
    pub index: u32,
    /// Where its first byte sits in the joined buffer.
    pub offset: u64,
    /// How many bytes it added.
    pub length: u64,
}

/// What an open chain held: its staged fragments, their bytes, and the sequence
/// number of the last of them.
#[cfg(feature = "reassembly")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainSoFar {
    /// How many fragments it had staged.
    pub fragments: u32,
    /// How many bytes they came to.
    pub bytes: u64,
    /// The sequence number of the last one.
    pub last_sn: u64,
}

#[cfg(feature = "reassembly")]
impl ChainSoFar {
    /// Take one more staged fragment of `length` bytes numbered `sn`.
    fn take(&mut self, length: u64, sn: u64) -> Placed {
        let placed = Placed {
            index: self.fragments,
            offset: self.bytes,
            length,
        };
        // Counts of what one chain holds: they saturate rather than wrap.
        self.fragments = self.fragments.saturating_add(1);
        self.bytes = self.bytes.saturating_add(length);
        self.last_sn = sn;
        placed
    }
}

/// The key a fragment chain is held under: the direction it travelled, whether
/// it is on the reliable channel, and its priority. The router keys a chain by
/// `(peer, reliable, priority)` and an observer holds one router per direction,
/// so this is the same key, read off the same fields.
#[cfg(feature = "reassembly")]
pub type ChainKey = (crate::passive::Direction, bool, crate::qos::Priority);

/// CHAIN IDENTITY, one per list, assigned in message order, and kept across a
/// front trim by the list that holds the messages (see [`MessageList`]).
///
/// # What the identity is, and what it is not
///
/// A number shared by every row that touched ONE chain, unique within its list
/// and counted from 0 in the order chains began. It is an identity for ROWS: it
/// says which fragments belong together, not where in any buffer they were
/// joined.
///
/// # Why it is folded here and cannot drift from the router
///
/// The fold follows the router's OWN outcome rather than re-judging anything:
///
/// * A fragment the router says displaced the chain open on its key (a `First`
///   restart, [`crate::passive::Carried::displaced`]) ends that chain first,
///   whatever its own outcome.
/// * `Begun` opens a new identity.
/// * `Continued` takes the key's open identity, or none when the chain began
///   before the first message the fold has seen.
/// * `Reassembled` and `Aborted` take it and close it, or mint one for a chain
///   that began and ended on this very fragment.
/// * `Refused` has none: no chain was allocated.
///
/// # Where each fragment went, and what an ended chain held
///
/// Beside each open identity the fold keeps what the chain has staged
/// ([`ChainSoFar`]), following the same outcomes: a `Begun`, `Continued` or
/// `Reassembled` fragment was staged at the end of the chain, so it is placed
/// at the chain's byte count and its fragment count; an `Aborted` one was not
/// staged, and the chain it ended is reported as it stood. A continuation of a
/// chain the fold never saw begin has no place: the bytes before it are not in
/// the list's history.
///
/// # The chains that never closed
///
/// A chain that ends without being reassembled is kept as an [`EndedChain`]
/// until [`Self::take_ended`] hands it on: one an `Aborted` row ended, one a
/// restart on its key displaced (the router's word on the restarting row), and
/// one the caller ends
/// with [`Self::end`] because the router's sweep did (its deadline passed, or
/// the capture ended). Each says what it had staged and, when its first
/// fragment began a message, what that message's head shows.
///
/// # When a chain's first fragment begins a message
///
/// When it carries the `First` marker, or when the chain before it on the same
/// key closed. A capture that joined in the middle of a chain, and the rest of a
/// chain that was aborted, begin a chain whose first bytes are the middle of a
/// message, and reading a head off them would name a message nobody sent.
#[cfg(feature = "reassembly")]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChainFold {
    next: u64,
    open: Vec<(ChainKey, OpenChain)>,
    /// Per key, whether the next chain to begin there begins at a message: the
    /// last chain there closed.
    boundary: Vec<(ChainKey, bool)>,
    /// The chains that ended without closing, not yet taken.
    ended: Vec<EndedChain>,
}

/// One open chain: its identity, what it has staged when the fold saw it from
/// its first fragment, and what its first fragment showed.
#[cfg(feature = "reassembly")]
#[derive(Clone, Debug, PartialEq)]
struct OpenChain {
    id: u64,
    held: ChainSoFar,
    first_sn: Option<u64>,
    /// `None` when its first fragment did not begin a message (see the type's
    /// doc), or when the fold did not see its first fragment. Read by the
    /// field-tree walker, so kept by a build that has one.
    #[cfg(feature = "dissect")]
    head: Option<crate::dissect::BatchHead>,
    starts_at_message: bool,
}

/// How a chain that never closed ended.
#[cfg(feature = "reassembly")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainEnding {
    /// A fragment row ended it, for the reason given; that row reads `aborted`.
    Aborted(crate::reassembly_dispatch::AbortReason),
    /// A fragment that began a new chain on its key ended it (the router's
    /// restart on a `First` marker); the new chain's first row reads `begun`,
    /// or `reassembled` when it is its whole chain, and carries the router's
    /// `displaced` word.
    Superseded,
    /// Its deadline passed with no fragment to continue it.
    Expired,
    /// The capture ended while it was open.
    AbandonedAtEnd,
}

#[cfg(feature = "reassembly")]
impl ChainEnding {
    /// The word a machine reads for how a chain ended.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Aborted(_) => "aborted",
            Self::Superseded => "superseded",
            Self::Expired => "expired",
            Self::AbandonedAtEnd => "abandoned_at_end",
        }
    }

    /// One ending of each kind, so a document's vocabulary and a test's walk of
    /// [`Self::word`] are one list (an abort stands for every reason: the reason
    /// is a word of its own).
    pub const ALL: [Self; 4] = [
        Self::Aborted(crate::reassembly_dispatch::AbortReason::OutOfOrder),
        Self::Superseded,
        Self::Expired,
        Self::AbandonedAtEnd,
    ];
}

/// One chain that ended without being reassembled.
#[cfg(feature = "reassembly")]
#[derive(Clone, Debug, PartialEq)]
pub struct EndedChain {
    /// Its identity, the one its rows carry.
    pub chain_id: u64,
    /// The key it was held under.
    pub key: ChainKey,
    /// How it ended.
    pub ending: ChainEnding,
    /// What it had staged when it ended: fragments, bytes, and the sequence
    /// number of the last, with that of the first.
    pub fragments: u32,
    /// The bytes those fragments came to.
    pub bytes: u64,
    /// The sequence number of its first fragment, when the fold saw it.
    pub first_sn: Option<u64>,
    /// The sequence number of its last staged fragment, when it staged one.
    pub last_sn: Option<u64>,
    /// Whether its first fragment began a message (see [`ChainFold`]).
    pub starts_at_message: bool,
    /// What that message's head shows, when it began one. Read by the field-tree
    /// walker, so present in a build that has one (`dissect`).
    #[cfg(feature = "dissect")]
    pub head: Option<crate::dissect::BatchHead>,
}

#[cfg(feature = "reassembly")]
impl ChainFold {
    /// Advance the fold by one message, and say what the router made of it and
    /// the identity of the chain it touched.
    ///
    /// `None` for a message that is not a fragment, or that carries no router
    /// outcome (a whole lz4 batch no message was read out of): the fold does not
    /// move. The identity is `None` for a continuation of a chain this fold never
    /// saw begin, and for a refusal.
    pub fn observe(&mut self, frame: &PassiveFrame) -> Option<ChainFact> {
        use crate::inbound::InboundFrame;
        use crate::passive::Carried;
        use crate::reassembly_dispatch::AbortReason;

        let Ok(InboundFrame::Fragment {
            reliable,
            priority,
            sn,
            payload,
            markers,
            ..
        }) = &frame.frame
        else {
            return None;
        };
        let (sn, length) = (*sn, payload.len() as u64);
        let key = (frame.direction, *reliable, *priority);
        let outcome = match &frame.carried {
            Carried::Fragment { outcome, .. } => *outcome,
            // The joiner handed a payload back on this fragment.
            Carried::Reassembled { .. } => IngestOutcome::Reassembled,
            // The router ran on a flow with no SN resolution and ended the chain
            // this fragment continued, because only the ring could have judged
            // the step. The session reports that as a variant of its own, so the
            // outcome is named here rather than carried: it is the one the
            // variant stands for.
            Carried::FragmentWithoutResolution => IngestOutcome::Aborted(AbortReason::Unresolvable),
            // `Undecompressible` is a whole lz4 batch no message was read out of,
            // so no fragment reached the router.
            Carried::Undecompressible | Carried::Nothing | Carried::Batch(_) => return None,
        };
        let mut fact = ChainFact {
            outcome,
            chain_id: None,
            sn,
            placed: None,
            held_at_abort: None,
        };
        // Whether a chain beginning on this fragment begins at a message.
        let starts = markers.first || self.at_boundary(key);
        // The chain the router ended for this fragment before deciding the
        // fragment's own: a restart ends the chain open on the fragment's own
        // key. Named by the router rather than inferred here, so a restart
        // that completes on its own fragment (`Reassembled`) ends the old chain
        // too instead of being joined to it. The observer's routers refuse a
        // start on a full pool rather than evict (`ReassemblyConfig::new`), so
        // `Evicted`, which names no key, does not reach this fold.
        if frame.carried.displaced() == Some(crate::reassembly_dispatch::DisplacedChain::Superseded)
        {
            if let Some(replaced) = self.take_open(key) {
                self.record_ended(key, replaced, ChainEnding::Superseded);
            }
        }
        match outcome {
            IngestOutcome::Begun => {
                let mut open = self.begin(sn, starts, payload);
                fact.chain_id = Some(open.id);
                fact.placed = Some(open.held.take(length, sn));
                self.set(key, open);
            }
            IngestOutcome::Continued => {
                if let Some(open) = self.open_mut(key) {
                    fact.chain_id = Some(open.id);
                    fact.placed = Some(open.held.take(length, sn));
                }
            }
            // The closing fragment was staged; a chain that began and closed on
            // it is one fragment long and starts at 0.
            IngestOutcome::Reassembled => {
                let mut open = match self.take_open(key) {
                    Some(open) => open,
                    None => self.begin(sn, starts, payload),
                };
                fact.chain_id = Some(open.id);
                fact.placed = Some(open.held.take(length, sn));
                self.set_boundary(key, true);
            }
            // The aborting fragment was not staged: the chain is reported as it
            // stood, and a chain the fold did not have open held nothing (its
            // first fragment was the one refused, so it is the chain's head).
            IngestOutcome::Aborted(why) => {
                let open = match self.take_open(key) {
                    Some(open) => open,
                    None => self.begin(sn, starts, payload),
                };
                fact.chain_id = Some(open.id);
                fact.held_at_abort = open.held_at_end();
                self.record_ended(key, open, ChainEnding::Aborted(why));
            }
            // A fragment refused for want of a start marker is the middle of a
            // message.
            IngestOutcome::Refused(_) => self.set_boundary(key, false),
        }
        Some(fact)
    }

    /// End the chain open on `key`, if one is, because the router's sweep ended
    /// it (`ending` is [`ChainEnding::Expired`] or
    /// [`ChainEnding::AbandonedAtEnd`]): the caller that drove the sweep says
    /// which keys it ended.
    pub fn end(&mut self, key: ChainKey, ending: ChainEnding) {
        if let Some(open) = self.take_open(key) {
            self.record_ended(key, open, ending);
        }
    }

    /// The chains that ended without closing since the last call, in the order
    /// they ended.
    pub fn take_ended(&mut self) -> Vec<EndedChain> {
        core::mem::take(&mut self.ended)
    }

    /// A new identity for a chain whose first fragment numbered `sn` carried
    /// `payload`, reading the message head off it when `starts` (in a build
    /// with the field-tree walker, which reads it).
    #[cfg_attr(not(feature = "dissect"), allow(unused_variables))]
    fn begin(&mut self, sn: u64, starts: bool, payload: &[u8]) -> OpenChain {
        let id = self.next;
        self.next = self.next.saturating_add(1);
        OpenChain {
            id,
            held: ChainSoFar {
                fragments: 0,
                bytes: 0,
                last_sn: 0,
            },
            first_sn: Some(sn),
            #[cfg(feature = "dissect")]
            head: if starts {
                crate::dissect::batch_head(payload)
            } else {
                None
            },
            starts_at_message: starts,
        }
    }

    /// Keep `open` as one that ended `ending`; the chain after it on `key`
    /// begins at a message only when a marker says so.
    fn record_ended(&mut self, key: ChainKey, open: OpenChain, ending: ChainEnding) {
        self.set_boundary(key, false);
        self.ended.push(EndedChain {
            chain_id: open.id,
            key,
            ending,
            fragments: open.held.fragments,
            bytes: open.held.bytes,
            first_sn: open.first_sn,
            last_sn: open.held_at_end().map(|held| held.last_sn),
            starts_at_message: open.starts_at_message,
            #[cfg(feature = "dissect")]
            head: open.head,
        });
    }

    /// Record `open` as the chain open on `key`.
    fn set(&mut self, key: ChainKey, open: OpenChain) {
        match self.open.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = open,
            None => self.open.push((key, open)),
        }
    }

    fn open_mut(&mut self, key: ChainKey) -> Option<&mut OpenChain> {
        self.open
            .iter_mut()
            .find(|(k, _)| *k == key)
            .map(|(_, open)| open)
    }

    /// Take the chain open on `key` off the open list.
    fn take_open(&mut self, key: ChainKey) -> Option<OpenChain> {
        let i = self.open.iter().position(|(k, _)| *k == key)?;
        Some(self.open.swap_remove(i).1)
    }

    fn at_boundary(&self, key: ChainKey) -> bool {
        self.boundary
            .iter()
            .find(|(k, _)| *k == key)
            .is_some_and(|(_, at)| *at)
    }

    fn set_boundary(&mut self, key: ChainKey, at: bool) {
        match self.boundary.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = at,
            None => self.boundary.push((key, at)),
        }
    }

    /// Bytes the fold holds on the heap: its open chains with what each one's
    /// head owns, each key's boundary, and the chains that ended and were not yet
    /// handed on, with what theirs own. Exact, as [`crate::heap_account`] counts.
    fn allocated_bytes(&self) -> usize {
        bytes_of([
            crate::heap_account::vec_bytes(&self.open),
            bytes_of(self.open.iter().map(|(_, open)| open.head_bytes())),
            crate::heap_account::vec_bytes(&self.boundary),
            crate::heap_account::vec_bytes(&self.ended),
            bytes_of(self.ended.iter().map(EndedChain::head_bytes)),
        ])
    }
}

#[cfg(feature = "reassembly")]
impl OpenChain {
    /// What the chain had staged, when it had staged anything: what it holds
    /// when it ends without closing.
    fn held_at_end(&self) -> Option<ChainSoFar> {
        (self.held.fragments > 0).then_some(self.held)
    }

    /// Bytes its head owns on the heap.
    fn head_bytes(&self) -> usize {
        #[cfg(feature = "dissect")]
        {
            head_bytes(self.head.as_ref())
        }
        #[cfg(not(feature = "dissect"))]
        {
            0
        }
    }
}

#[cfg(feature = "reassembly")]
impl EndedChain {
    /// Bytes its head owns on the heap.
    fn head_bytes(&self) -> usize {
        #[cfg(feature = "dissect")]
        {
            head_bytes(self.head.as_ref())
        }
        #[cfg(not(feature = "dissect"))]
        {
            0
        }
    }
}

/// Bytes a chain's message head owns on the heap: the suffix of the key it
/// names, as its buffer allocated it.
#[cfg(all(feature = "reassembly", feature = "dissect"))]
fn head_bytes(head: Option<&crate::dissect::BatchHead>) -> usize {
    head.and_then(|head| head.keyexpr.as_ref())
        .and_then(|key| key.suffix.as_ref())
        .map_or(0, alloc::string::String::capacity)
}

/// An abort's reason as a number below 8, for a packed column, and back.
/// Exhaustive both ways, and held to each other by a test.
#[cfg(feature = "reassembly")]
const fn abort_code(why: crate::reassembly_dispatch::AbortReason) -> u64 {
    use crate::reassembly_dispatch::AbortReason as A;
    match why {
        A::OutOfOrder => 0,
        A::CapacityOverflow => 1,
        A::SenderDropped => 2,
        A::Superseded => 3,
        A::Unresolvable => 4,
    }
}

#[cfg(feature = "reassembly")]
const fn abort_of_code(code: u64) -> Option<crate::reassembly_dispatch::AbortReason> {
    use crate::reassembly_dispatch::AbortReason as A;
    Some(match code {
        0 => A::OutOfOrder,
        1 => A::CapacityOverflow,
        2 => A::SenderDropped,
        3 => A::Superseded,
        4 => A::Unresolvable,
        _ => return None,
    })
}

/// A refusal's reason as a number below 8, and back; see [`abort_code`].
#[cfg(feature = "reassembly")]
const fn refuse_code(why: crate::reassembly_dispatch::RefuseReason) -> u64 {
    use crate::reassembly_dispatch::RefuseReason as R;
    match why {
        R::PeerQuota => 0,
        R::PoolExhausted => 1,
        R::MissingStartMarker => 2,
    }
}

#[cfg(feature = "reassembly")]
const fn refuse_of_code(code: u64) -> Option<crate::reassembly_dispatch::RefuseReason> {
    use crate::reassembly_dispatch::RefuseReason as R;
    Some(match code {
        0 => R::PeerQuota,
        1 => R::PoolExhausted,
        2 => R::MissingStartMarker,
        _ => return None,
    })
}

/// The bits of a [`ChainRows`] word that are the outcome's code: the outcome in
/// the low three, its reason in the three above.
#[cfg(feature = "reassembly")]
const OUTCOME_BITS: u64 = 0b11_1111;

/// A router's outcome as a number of [`OUTCOME_BITS`], and back.
#[cfg(feature = "reassembly")]
const fn outcome_code(outcome: IngestOutcome) -> u64 {
    match outcome {
        IngestOutcome::Begun => 0,
        IngestOutcome::Continued => 1,
        IngestOutcome::Reassembled => 2,
        IngestOutcome::Aborted(why) => 3 | (abort_code(why) << 3),
        IngestOutcome::Refused(why) => 4 | (refuse_code(why) << 3),
    }
}

#[cfg(feature = "reassembly")]
const fn outcome_of_code(code: u64) -> Option<IngestOutcome> {
    Some(match code & 0b111 {
        0 => IngestOutcome::Begun,
        1 => IngestOutcome::Continued,
        2 => IngestOutcome::Reassembled,
        3 => match abort_of_code(code >> 3) {
            Some(why) => IngestOutcome::Aborted(why),
            None => return None,
        },
        4 => match refuse_of_code(code >> 3) {
            Some(why) => IngestOutcome::Refused(why),
            None => return None,
        },
        _ => return None,
    })
}

/// The columns of a [`ChainRows`] row, in order, and how each is kept.
#[cfg(feature = "reassembly")]
const CHAIN_ROW_KINDS: [Kind; 6] = [
    Kind::Rising, // produced: the row's produced-index
    Kind::Rising, // minted: the identities the fold had handed out once it met the row
    Kind::Plain,  // back: how many of them came after the row's own
    Kind::Plain,  // word: the outcome's code, and the two flags below
    Kind::Plain,  // index: its place among the chain's staged fragments
    Kind::Plain,  // offset: where its first byte sits in the joined buffer
];

/// A [`ChainRows`] word's flag: the row has a chain identity.
#[cfg(feature = "reassembly")]
const ROW_HAS_ID: u64 = 1 << 6;

/// A [`ChainRows`] word's flag: the row was placed in its chain.
#[cfg(feature = "reassembly")]
const ROW_PLACED: u64 = 1 << 7;

/// What the chain fold made of each fragment row a list holds, by
/// produced-index, as packed columns ([`crate::column_log`]): the facts of the
/// ROW, and none its frame or its chain already carries.
///
/// A row keeps its produced-index, its outcome with its reason, its chain's
/// identity, and its index and offset in that chain. It does not keep its
/// sequence number or its length, which its frame carries
/// ([`MessageList::chain_of`] reads them there), nor what an aborted chain had
/// staged, which is a fact of the chain and kept once in [`EndedChains`].
///
/// The identity is kept as the count of identities the fold had handed out and
/// the distance back from the newest of them, not as itself: two conduits'
/// chains interleave, so a row's identity can be below the one before it, which
/// a rising column would answer with a new chunk, while the count only rises and
/// the distance is the few chains open at once. A row in a chunk of dense
/// fragments is a few bytes.
#[cfg(feature = "reassembly")]
#[derive(Debug)]
struct ChainRows {
    log: ColumnLog<6>,
}

#[cfg(feature = "reassembly")]
impl Default for ChainRows {
    fn default() -> Self {
        Self {
            log: ColumnLog::new(CHAIN_ROW_KINDS),
        }
    }
}

/// One row of [`ChainRows`], as it reads back.
#[cfg(feature = "reassembly")]
struct ChainRowFacts {
    outcome: IngestOutcome,
    chain_id: Option<u64>,
    /// Index and offset.
    placed: Option<(u32, u64)>,
}

#[cfg(feature = "reassembly")]
impl ChainRows {
    /// Keep what the fold made of the row at `produced`, `minted` being the
    /// identities it had handed out once it met the row. Rows arrive in
    /// produced order.
    fn push(&mut self, produced: u64, minted: u64, fact: &ChainFact) {
        let mut word = outcome_code(fact.outcome);
        // An identity is one the fold handed out, so it is below the count.
        let back = match fact.chain_id {
            Some(id) => {
                word |= ROW_HAS_ID;
                minted.saturating_sub(1).saturating_sub(id)
            }
            None => 0,
        };
        let (index, offset) = match fact.placed {
            Some(placed) => {
                word |= ROW_PLACED;
                (u64::from(placed.index), placed.offset)
            }
            None => (0, 0),
        };
        self.log
            .push_back([produced, minted, back, word, index, offset]);
    }

    /// The row at `produced`, if it is held and the fold moved it.
    fn get(&self, produced: u64) -> Option<ChainRowFacts> {
        let (at_produced, row) = self.at(self.place_of(produced))?;
        (at_produced == produced).then_some(row)
    }

    /// Where the row at `produced` stands among these, or would.
    fn place_of(&self, produced: u64) -> usize {
        self.log.partition_point_by_column(0, |p| p < produced)
    }

    /// The rows whose pieces make the chain the row at `completing` completed, in
    /// order and itself last; `None` when one of them is no longer held. A walk
    /// back over the rows that came while the chain was open.
    fn pieces(&self, completing: u64) -> Option<Vec<u64>> {
        let at = self.place_of(completing);
        let (_, last) = self.at(at)?;
        let mut left = last.placed?.0;
        let mut pieces = alloc::vec![completing];
        let mut before = at;
        while left > 0 {
            before = before.checked_sub(1)?;
            let (produced, row) = self.at(before)?;
            if row.chain_id == last.chain_id
                && row
                    .placed
                    .is_some_and(|(index, _)| Some(index) == left.checked_sub(1))
            {
                pieces.push(produced);
                left = left.saturating_sub(1);
            }
        }
        pieces.reverse();
        Some(pieces)
    }

    /// The `at`-th row kept, with its produced-index.
    fn at(&self, at: usize) -> Option<(u64, ChainRowFacts)> {
        let [produced, minted, back, word, index, offset] = self.log.get(at)?;
        let chain_id = if word & ROW_HAS_ID != 0 {
            Some(minted.saturating_sub(1).saturating_sub(back))
        } else {
            None
        };
        let placed = if word & ROW_PLACED != 0 {
            Some((u32::try_from(index).ok()?, offset))
        } else {
            None
        };
        let row = ChainRowFacts {
            outcome: outcome_of_code(word & OUTCOME_BITS)?,
            chain_id,
            placed,
        };
        Some((produced, row))
    }

    /// Let go of every row before `end`.
    fn release_before(&mut self, end: u64) {
        self.log.release(self.place_of(end));
    }

    fn allocated_bytes(&self) -> usize {
        self.log.allocated_bytes()
    }
}

/// The columns of an [`EndedChains`] entry, in order, and how each is kept.
#[cfg(feature = "reassembly")]
const ENDED_KINDS: [Kind; 8] = [
    Kind::Rising, // rows_end: the produced-index every row of the chain is below
    Kind::Plain,  // chain_id
    Kind::Plain,  // word: the key, the ending and the flags below
    Kind::Plain,  // fragments staged
    Kind::Plain,  // bytes staged
    Kind::Plain,  // first_sn
    Kind::Plain,  // last_sn
    Kind::Plain,  // the id of the key the head names
];

/// The fields of an [`EndedChains`] word: where each starts, or its one bit.
/// The head's are read only by a build with the field-tree walker, and only it has them.
#[cfg(feature = "reassembly")]
mod ended_word {
    /// The chain travelled in direction `B`.
    pub const DIRECTION_B: u64 = 1 << 0;
    /// It was on the reliable channel.
    pub const RELIABLE: u64 = 1 << 1;
    /// Three bits: its priority's wire value.
    pub const PRIORITY: u32 = 2;
    /// Two bits: aborted, superseded, expired, abandoned at the end.
    pub const ENDING: u32 = 5;
    /// Three bits: an abort's reason.
    pub const REASON: u32 = 7;
    /// Its first fragment began a message.
    pub const STARTS_AT_MESSAGE: u64 = 1 << 10;
    /// The fold saw its first fragment's sequence number.
    pub const FIRST_SN: u64 = 1 << 11;
    /// It staged a fragment, whose sequence number is kept.
    pub const LAST_SN: u64 = 1 << 12;
    /// Its first fragment's head was read.
    #[cfg(feature = "dissect")]
    pub const HEAD: u64 = 1 << 13;
    /// The head names a network message.
    #[cfg(feature = "dissect")]
    pub const MESSAGE: u64 = 1 << 14;
    /// Five bits: that message's network MID.
    #[cfg(feature = "dissect")]
    pub const MID: u32 = 15;
    /// The head names a key.
    #[cfg(feature = "dissect")]
    pub const KEYEXPR: u64 = 1 << 20;
    /// The key's `M` bit.
    #[cfg(feature = "dissect")]
    pub const MAPPING: u64 = 1 << 21;
    /// The key has a suffix, kept beside the columns.
    #[cfg(feature = "dissect")]
    pub const SUFFIX: u64 = 1 << 22;
}

/// The chains of a list that ended without being reassembled, in the order they
/// ended, each with the produced-index every row of it is below, as packed
/// columns ([`crate::column_log`]), and the suffix of the key a chain's head
/// names, when it has one, beside them.
///
/// A chain is one entry whatever its length, and it is the one place what an
/// aborted chain had staged is kept: the row that aborted it reads it here
/// ([`Self::held_at_abort`]).
#[cfg(feature = "reassembly")]
#[derive(Debug)]
struct EndedChains {
    log: ColumnLog<8>,
    /// By the entry's number among every entry this log was ever given.
    #[cfg(feature = "dissect")]
    suffixes: SortedChunks<u64, alloc::boxed::Box<str>>,
    /// Entries ever pushed.
    pushed: u64,
}

#[cfg(feature = "reassembly")]
impl Default for EndedChains {
    fn default() -> Self {
        Self {
            log: ColumnLog::new(ENDED_KINDS),
            #[cfg(feature = "dissect")]
            suffixes: SortedChunks::new(),
            pushed: 0,
        }
    }
}

#[cfg(feature = "reassembly")]
impl EndedChains {
    /// Keep `ended`, every row of which is below `rows_end`. Entries arrive in
    /// the order their chains ended, which is the order of `rows_end`.
    fn push(&mut self, rows_end: u64, ended: EndedChain) {
        use ended_word as w;
        let (direction, reliable, priority) = ended.key;
        let mut word = u64::from(priority.wire_byte()) << w::PRIORITY;
        if direction == Direction::B {
            word |= w::DIRECTION_B;
        }
        if reliable {
            word |= w::RELIABLE;
        }
        word |= match ended.ending {
            ChainEnding::Aborted(why) => abort_code(why) << w::REASON,
            ChainEnding::Superseded => 1 << w::ENDING,
            ChainEnding::Expired => 2 << w::ENDING,
            ChainEnding::AbandonedAtEnd => 3 << w::ENDING,
        };
        if ended.starts_at_message {
            word |= w::STARTS_AT_MESSAGE;
        }
        if ended.first_sn.is_some() {
            word |= w::FIRST_SN;
        }
        if ended.last_sn.is_some() {
            word |= w::LAST_SN;
        }
        #[cfg_attr(not(feature = "dissect"), allow(unused_mut))]
        let mut keyexpr_id = 0;
        #[cfg(feature = "dissect")]
        if let Some(head) = ended.head {
            word |= w::HEAD;
            if let Some(mid) = head.message.and_then(|m| m.network_mid()) {
                word |= w::MESSAGE | (u64::from(mid & 0x1F) << w::MID);
            }
            if let Some(key) = head.keyexpr {
                word |= w::KEYEXPR;
                keyexpr_id = key.id;
                if key.mapping != 0 {
                    word |= w::MAPPING;
                }
                if let Some(suffix) = key.suffix {
                    word |= w::SUFFIX;
                    self.suffixes.insert(self.pushed, suffix.into_boxed_str());
                }
            }
        }
        self.log.push_back([
            rows_end,
            ended.chain_id,
            word,
            u64::from(ended.fragments),
            ended.bytes,
            ended.first_sn.unwrap_or(0),
            ended.last_sn.unwrap_or(0),
            keyexpr_id,
        ]);
        self.pushed = self.pushed.saturating_add(1);
    }

    /// The number, among every entry ever pushed, of the oldest one held.
    fn first_number(&self) -> u64 {
        // Never more held than pushed.
        self.pushed.saturating_sub(self.log.len() as u64)
    }

    /// Let go of every chain whose rows are all before `end`.
    fn release_before(&mut self, end: u64) {
        let gone = self
            .log
            .partition_point_by_column(0, |rows_end| rows_end <= end);
        #[cfg(feature = "dissect")]
        {
            let first = self.first_number();
            let _ = self
                .suffixes
                .remove_range(&first..&first.saturating_add(gone as u64));
        }
        self.log.release(gone);
    }

    /// What the chain `chain_id` had staged when the row just below `rows_end`
    /// aborted it, when it had staged anything.
    fn held_at_abort(&self, rows_end: u64, chain_id: u64) -> Option<ChainSoFar> {
        let from = self.log.partition_point_by_column(0, |end| end < rows_end);
        let [_, _, _, fragments, bytes, _, last_sn, _] = self
            .log
            .iter_from(from)
            .take_while(|row| row[0] == rows_end)
            .find(|row| row[1] == chain_id && (row[2] >> ended_word::ENDING) & 0b11 == 0)?;
        Some(ChainSoFar {
            fragments: u32::try_from(fragments).ok().filter(|n| *n > 0)?,
            bytes,
            last_sn,
        })
    }

    /// Every chain held, oldest first.
    fn iter(&self) -> impl Iterator<Item = EndedChain> + '_ {
        self.log
            .iter_from(0)
            .zip(self.first_number()..)
            .filter_map(|(row, number)| self.read(row, number))
    }

    /// The entry `row`, which is number `number`; `None` only for a word this log
    /// did not write.
    #[cfg_attr(not(feature = "dissect"), allow(unused_variables))]
    fn read(&self, row: [u64; 8], number: u64) -> Option<EndedChain> {
        use ended_word as w;
        let [_, chain_id, word, fragments, bytes, first_sn, last_sn, keyexpr_id] = row;
        let direction = if word & w::DIRECTION_B != 0 {
            Direction::B
        } else {
            Direction::A
        };
        let priority = crate::qos::Priority::from_wire(((word >> w::PRIORITY) & 0b111) as u8);
        let ending = match (word >> w::ENDING) & 0b11 {
            0 => ChainEnding::Aborted(abort_of_code((word >> w::REASON) & 0b111)?),
            1 => ChainEnding::Superseded,
            2 => ChainEnding::Expired,
            _ => ChainEnding::AbandonedAtEnd,
        };
        #[cfg(feature = "dissect")]
        let head = (word & w::HEAD != 0).then(|| crate::dissect::BatchHead {
            message: if word & w::MESSAGE != 0 {
                crate::dissect::MessageName::of_network(((word >> w::MID) & 0x1F) as u8)
            } else {
                None
            },
            keyexpr: (word & w::KEYEXPR != 0).then(|| crate::dissect::HeadKeyexpr {
                id: keyexpr_id,
                mapping: u8::from(word & w::MAPPING != 0),
                suffix: if word & w::SUFFIX != 0 {
                    self.suffixes
                        .get(&number)
                        .map(|suffix| alloc::string::String::from(&**suffix))
                } else {
                    None
                },
            }),
        });
        Some(EndedChain {
            chain_id,
            key: (direction, word & w::RELIABLE != 0, priority),
            ending,
            fragments: u32::try_from(fragments).ok()?,
            bytes,
            first_sn: (word & w::FIRST_SN != 0).then_some(first_sn),
            last_sn: (word & w::LAST_SN != 0).then_some(last_sn),
            starts_at_message: word & w::STARTS_AT_MESSAGE != 0,
            #[cfg(feature = "dissect")]
            head,
        })
    }

    /// Bytes held on the heap: the columns, and the suffixes with the slots that
    /// hold them.
    fn allocated_bytes(&self) -> usize {
        #[cfg(feature = "dissect")]
        let suffixes = bytes_of([
            self.suffixes.allocated_bytes(),
            bytes_of(self.suffixes.values().map(|suffix| suffix.len())),
        ]);
        #[cfg(not(feature = "dissect"))]
        let suffixes = 0;
        self.log.allocated_bytes().saturating_add(suffixes)
    }
}

impl MessageList {
    /// An empty list.
    pub fn new() -> Self {
        Self {
            rows: Store::default(),
            produced: 0,
            #[cfg(feature = "reassembly")]
            chain_prefix: ChainFold::default(),
            #[cfg(feature = "reassembly")]
            chains: ChainFacts::default(),
            whole_units: alloc::collections::BTreeMap::new(),
            whole_bodies: SortedChunks::new(),
            whole_body_bytes: 0,
            declared_in_log: 0,
            oldest: crate::oldest_instant::OldestInstant::new(),
        }
    }

    /// The earliest capture instant among the messages held, in nanoseconds, or
    /// `None` when none carries one. Kept as messages are appended and
    /// discarded, so asking reads one row's head and walks none.
    pub fn oldest_observed_ns(&self) -> Option<u64> {
        let row = self.oldest.oldest_row()?;
        instant_in(&self.rows, self.first_produced(), row)
    }

    /// The produced-index of the oldest message held: never more are held than
    /// were appended.
    fn first_produced(&self) -> u64 {
        self.produced.saturating_sub(self.len() as u64)
    }

    /// Note the rows appended from produced-index `from` on in the earliest
    /// instant kept: called by every door that appends, once the rows are in.
    fn note_instants(&mut self, from: u64) {
        let first_produced = self.first_produced();
        let end = self.produced;
        let Self { rows, oldest, .. } = self;
        let rows: &Store = rows;
        for row in from..end {
            oldest.push(row, instant_in(rows, first_produced, row), |earlier| {
                instant_in(rows, first_produced, earlier)
            });
        }
    }

    /// The bytes of the unit kept whole that the row at produced-index
    /// `produced` belongs to, if it is one ([`Self::whole_units`]).
    fn whole_unit(&self, produced: u64) -> Option<&[u8]> {
        let (&first, (rows, bytes)) = self.whole_units.range(..=produced).next_back()?;
        (produced < first.saturating_add(*rows)).then_some(&**bytes)
    }

    /// What the chain fold made of the row at produced-index `produced`, which is
    /// `frame`: the router's outcome, the identity of the chain it touched and
    /// where its bytes went in it, as a walk of every message the list was ever
    /// appended would find them; `None` for a row that is not a fragment or
    /// carries no outcome, and for one not held.
    ///
    /// The row's sequence number and its length are read off `frame`, which
    /// carries them, and what an aborted chain had staged off the chain's entry
    /// among the ended ones ([`Self::ended_chains`]): the list keeps neither a
    /// second time.
    #[cfg(feature = "reassembly")]
    pub fn chain_of(&self, produced: u64, frame: &PassiveFrame) -> Option<ChainFact> {
        let row = self.chains.rows.get(produced)?;
        let Ok(InboundFrame::Fragment { sn, payload, .. }) = &frame.frame else {
            // The fold kept a fact only for a fragment, and a row reads back as
            // the frame it was appended as: this is not that row.
            debug_assert!(false, "the row at {produced} is not the fragment it was");
            return None;
        };
        let held_at_abort = match row.outcome {
            // The chain the row aborted ended with it: every row of it is
            // below the one after this.
            IngestOutcome::Aborted(_) => row.chain_id.and_then(|id| {
                self.chains
                    .ended
                    .held_at_abort(produced.saturating_add(1), id)
            }),
            _ => None,
        };
        let length = |offset: u64| match &frame.carried {
            // The completed message ends with this piece. A reading by a front
            // that stopped inside the piece says how much it left of the message
            // alone ([`PassiveFrame::payload_unread`]).
            crate::passive::Carried::Reassembled { joined, .. } => {
                let message = joined.len().saturating_add(frame.payload_unread);
                (message as u64).saturating_sub(offset)
            }
            _ => payload.len().saturating_add(frame.payload_unread) as u64,
        };
        Some(ChainFact {
            outcome: row.outcome,
            chain_id: row.chain_id,
            sn: *sn,
            placed: row.placed.map(|(index, offset)| Placed {
                index,
                offset,
                length: length(offset),
            }),
            held_at_abort,
        })
    }

    /// Move the chain fold by the message about to be appended at `produced`.
    #[cfg_attr(not(feature = "reassembly"), allow(unused_variables))]
    fn note_chain(&mut self, produced: u64, frame: &PassiveFrame) {
        #[cfg(feature = "reassembly")]
        if let Some(fact) = self.chains.fold.observe(frame) {
            let chains = &mut self.chains;
            chains.rows.push(produced, chains.fold.next, &fact);
            for ended in chains.fold.ended.drain(..) {
                chains.ended.push(produced.saturating_add(1), ended);
            }
        }
    }

    /// End the chains the router's sweep ended on this list's flow: `keys` are
    /// the chain keys it released, `ending` why. Called by the driver that ran
    /// the sweep, before the messages of the packet that moved the clock are
    /// appended, so a chain is ended where the router ended it.
    #[cfg(feature = "reassembly")]
    pub fn end_chains(&mut self, keys: impl IntoIterator<Item = ChainKey>, ending: ChainEnding) {
        let chains = &mut self.chains;
        for key in keys {
            chains.fold.end(key, ending);
        }
        let rows_end = self.produced;
        for ended in chains.fold.ended.drain(..) {
            chains.ended.push(rows_end, ended);
        }
    }

    /// The chains that ended without being reassembled and still have a row
    /// held, in the order they ended, each read out of the columns that keep it.
    #[cfg(feature = "reassembly")]
    pub fn ended_chains(&self) -> impl Iterator<Item = EndedChain> + '_ {
        self.chains.ended.iter()
    }

    /// The chain fold the messages this list has DISCARDED left behind: the state
    /// a reader that begins at the first message the list holds must start from to
    /// number chains as one that saw every message would. See the field's own doc.
    #[cfg(feature = "reassembly")]
    pub fn chain_prefix(&self) -> &ChainFold {
        &self.chain_prefix
    }

    /// Append one decoded message, kept whole.
    pub fn push(&mut self, frame: PassiveFrame) {
        let packet = match frame.offset_space {
            OffsetSpace::PacketIndex => frame.stream_offset as u64,
            _ => 0,
        };
        self.push_whole(frame, packet);
    }

    /// Append one message kept as its decoded frame, which came in `packet`.
    fn push_whole(&mut self, frame: PassiveFrame, packet: u64) {
        self.note_chain(self.produced, &frame);
        let bytes = frame.body_heap();
        if bytes > 0 {
            self.whole_bodies
                .insert(self.produced, WholeBody { bytes, packet });
            self.whole_body_bytes = self.whole_body_bytes.saturating_add(bytes);
        }
        match &mut self.rows {
            Store::Held(log) => {
                self.declared_in_log = self.declared_in_log.saturating_add(frame.declared_heap());
                log.push_back(frame);
            }
            Store::Indexed(index) => index.push_held(self.produced, frame),
        }
        let produced = self.produced;
        self.produced = produced.saturating_add(1);
        self.note_instants(produced);
    }

    /// Append a decoded batch, which is what a datagram unit yields.
    pub fn append(&mut self, frames: impl IntoIterator<Item = PassiveFrame>) {
        // Counted as they go in rather than from the iterator's size hint, which
        // an `IntoIterator` may report and not deliver.
        for frame in frames {
            self.push(frame);
        }
    }

    /// Append every record of one framing unit, as
    /// `PassiveSession::next_unit_with` hands it out.
    ///
    /// Open-debt item 924, step 4b — a unit read off a byte stream is kept as
    /// index entries: the records are let go here, and read again from the
    /// stream's bytes when a reader asks for them ([`Messages`]). That needs
    /// what the session knew when it read the unit ([`ReadUnit::start`]),
    /// coordinates an entry can carry, and the unit's bytes in `source`, whole:
    /// a holder bounded by a byte ceiling can have released the front of a unit
    /// before its last byte arrived. A unit that lacks any of the three is kept
    /// whole instead, which reads the same.
    pub fn push_unit(&mut self, unit: ReadUnit, source: &dyn UnitBytes) {
        let ReadUnit { start, frames } = unit;
        // A unit whose front the stream let go of is placed by its end.
        let packet = frames
            .first()
            .and_then(|first| {
                let end = first.wire_end.map(|end| end.saturating_sub(1));
                core::iter::once(first.stream_offset)
                    .chain(end)
                    .find_map(|at| source.packet_of(first.direction, at))
            })
            .unwrap_or(0);
        let readable = start.filter(|_| {
            frames.iter().all(UnitRow::can_hold_streamed)
                && frames.first().is_some_and(|first| {
                    let body = first.stream_offset.saturating_add(first.prefix_width);
                    first.wire_end.is_some_and(|end| {
                        source.stream_bytes(first.direction, body, end).is_some()
                    })
                })
        });
        let Some(start) = readable else {
            for frame in frames {
                self.push_whole(frame, packet);
            }
            return;
        };
        let produced = self.produced;
        for (k, frame) in frames.iter().enumerate() {
            self.note_chain(produced.saturating_add(k as u64), frame);
        }
        let pieces = self.pieces_completed(produced, &frames);
        self.with_index(|index| {
            index.push_unit(
                produced,
                start,
                &frames,
                Locus::Streamed,
                None,
                pieces,
                packet,
            );
        });
        self.produced = produced.saturating_add(frames.len() as u64);
        self.note_instants(produced);
    }

    /// Append every record of one datagram unit, as
    /// `PassiveSession::next_datagram_unit_on` hands it out, with `bytes` the
    /// unit as it was read and `handshake` the link's.
    ///
    /// Open-debt item 924, step 4c (`docs/dissect-row-index.md`, D8) — the
    /// unit's bytes go into the list's unit log, and its records are read again
    /// from there. `in_container` is where `bytes` sit in the capture container
    /// the list's holder lends, when they do: the log then remembers that place
    /// and keeps no copy, and a reader hands the container in with its source
    /// ([`UnitBytes::container`]). A unit an entry cannot stand for (a record
    /// inadmissible on its link, a coordinate past an entry's fields) is kept
    /// whole, which reads the same, and logs nothing.
    pub fn push_datagram(
        &mut self,
        unit: ReadUnit,
        bytes: &[u8],
        in_container: Option<usize>,
        handshake: LinkHandshake,
    ) {
        self.push_logged(
            unit,
            bytes,
            |log| log.place(bytes, in_container),
            None,
            handshake,
        );
    }

    /// [`Self::push_datagram`] for a unit whose bytes are the stream's own: they
    /// stand at `at` of its direction's reassembled stream, `len` of them, and the
    /// list keeps no copy (a [`LogPlace::Stream`]).
    ///
    /// A WebSocket message that is one unmasked frame is such a unit: its payload
    /// is the frame's bytes after the header, in the stream where the holder keeps
    /// them (or lends them), and a copy of it is a second copy of what the stream
    /// holds. The list reads it back through its source
    /// ([`UnitBytes::stream_bytes`]) and, as it does a streamed unit, is told
    /// before the stream lets go of those bytes ([`Self::keep_before`]).
    /// A masked frame (every one a client sends) is the same with `masked`: its
    /// bytes in the stream are XORed with the four that stand just before them
    /// (the masking key is the last of the frame's header), and the list unmasks
    /// them as it reads. A message joined out of fragments stands nowhere in the
    /// stream and is [`Self::push_datagram`]'s.
    ///
    /// `payload` is the unit as it was read (unmasked). The list keeps a copy
    /// of it only where it keeps the unit whole, which is when an entry cannot
    /// stand for it, and hands it out as the unit's bytes
    /// ([`Messages::unit_bytes`]); otherwise it reads only its length.
    pub fn push_datagram_in_stream(
        &mut self,
        unit: ReadUnit,
        at: usize,
        payload: &[u8],
        masked: bool,
        handshake: LinkHandshake,
    ) {
        let place = if masked {
            LogPlace::StreamMasked(at)
        } else {
            LogPlace::Stream(at)
        };
        self.push_logged(unit, payload, |_| place, None, handshake);
    }

    /// [`Self::push_datagram_in_stream`] for a unit joined out of several
    /// stretches of the stream, in order: a WebSocket message fragmented into
    /// frames, whose payload is the frames' payloads one after another and so
    /// stands as one run nowhere in the stream. The list keeps the stretches
    /// (once per unit, [`LogPlace::Frames`]) and joins them as it reads, a copy
    /// that lives for the read, and is told before the stream lets go of the
    /// first of them, as for a unit that is one stretch.
    ///
    /// The lengths of `stretches` add up to `payload`'s, the unit as it was read
    /// (joined and unmasked), which the list keeps as
    /// [`Self::push_datagram_in_stream`] says. A unit of one stretch is
    /// [`Self::push_datagram_in_stream`]'s.
    pub fn push_datagram_in_frames(
        &mut self,
        unit: ReadUnit,
        stretches: Stretches,
        payload: &[u8],
        handshake: LinkHandshake,
    ) {
        let place = LogPlace::Frames(stretches.first().needs_from());
        let spans = stretches.into_vec();
        debug_assert_eq!(
            spans.iter().map(|span| span.len as usize).sum::<usize>(),
            payload.len(),
            "the stretches are the payload"
        );
        self.push_logged(unit, payload, |_| place, Some(spans), handshake);
    }

    /// The body of all three: the unit's bytes, `bytes` as it was read, are at
    /// the place `place` gives the log, and its records are read again from
    /// there. `spans` are the stretches of a [`LogPlace::Frames`] unit, which
    /// the index keeps.
    ///
    /// A unit an entry cannot stand for is kept whole instead and logs nothing.
    /// It keeps `bytes` beside its rows ([`Self::whole_units`]), whichever of
    /// the three doors it came through: every unit of a list then answers
    /// [`Messages::unit_bytes`] alike, logged or kept whole.
    fn push_logged(
        &mut self,
        unit: ReadUnit,
        bytes: &[u8],
        place: impl FnOnce(&mut UnitLog) -> LogPlace,
        spans: Option<Vec<StreamSpan>>,
        handshake: LinkHandshake,
    ) {
        let len = bytes.len();
        let ReadUnit { start, frames } = unit;
        // A unit a layer below framed (a WebSocket message) says where its bytes
        // end in the stream it was carried in, which its own bytes cannot say;
        // every record of it says the same, and the entries keep it once.
        let wire_end = frames.first().and_then(|first| first.wire_end);
        let readable = start.filter(|_| {
            u32::try_from(len).is_ok()
                && frames
                    .iter()
                    .all(|frame| UnitRow::can_hold_logged(frame) && frame.wire_end == wire_end)
        });
        let Some(start) = readable else {
            let first = self.produced;
            let packet = frames.first().map(|first| first.stream_offset as u64);
            let rows = frames.len() as u64;
            self.append(frames);
            if let Some(packet) = packet {
                self.whole_units.insert(first, (rows, bytes.into()));
                self.whole_body_bytes = self.whole_body_bytes.saturating_add(len);
                self.note_whole_unit(first, packet);
            }
            return;
        };
        let produced = self.produced;
        for (k, frame) in frames.iter().enumerate() {
            self.note_chain(produced.saturating_add(k as u64), frame);
        }
        let pieces = self.pieces_completed(produced, &frames);
        let packet = frames.first().map_or(0, |first| first.stream_offset as u64);
        self.with_index(|index| {
            let place = place(&mut index.log);
            index.push_unit(
                produced,
                start,
                &frames,
                Locus::Logged {
                    place,
                    len,
                    handshake,
                    wire_end,
                },
                spans,
                pieces,
                packet,
            );
        });
        self.produced = produced.saturating_add(frames.len() as u64);
        self.note_instants(produced);
    }

    /// Name `row`, the first held of a unit whose bytes are in
    /// [`Self::whole_units`], among the rows with a body: the bytes are let go of
    /// through it, whether or not its frame holds any.
    fn note_whole_unit(&mut self, row: u64, packet: u64) {
        if !self.whole_bodies.contains_key(&row) {
            self.whole_bodies
                .insert(row, WholeBody { bytes: 0, packet });
        }
    }

    /// `use_index` over the list's index, made of the rows it keeps whole if it
    /// has none yet: what a list that begins to keep entries turns into,
    /// whatever it held. The list holds the index again when `use_index` is done.
    fn with_index<R>(&mut self, use_index: impl FnOnce(&mut Index) -> R) -> R {
        let held = self.len() as u64;
        let mut index = match core::mem::take(&mut self.rows) {
            Store::Indexed(index) => index,
            Store::Held(log) => {
                let mut index = Box::<Index>::default();
                self.declared_in_log = 0;
                let first_produced = self.produced.saturating_sub(held);
                for (k, frame) in log.into_iter().enumerate() {
                    index.push_held(first_produced.saturating_add(k as u64), frame);
                }
                index
            }
        };
        let answer = use_index(&mut index);
        self.rows = Store::Indexed(index);
        answer
    }

    /// R2102 (open-debt item 524) — messages ever appended here, never
    /// decremented.
    ///
    /// See the field's own doc for why a position in the list cannot do this
    /// job.
    pub fn produced(&self) -> u64 {
        self.produced
    }

    /// Discard the `rows` oldest messages for a bound, counting each into `census`,
    /// and say how many went: fewer where the list holds fewer, because a bound
    /// that cannot be met must not take the capture down with it.
    ///
    /// Only the oldest go: a place would be an invitation to write a second policy.
    /// `declared` is handed what [`Self::release_while`] hands it, and a message
    /// costs what it costs there, whether the rows go together or one at a time.
    pub fn discard_oldest(
        &mut self,
        source: &dyn UnitBytes,
        rows: usize,
        census: &mut DroppedFrameCensus,
        mut declared: impl FnMut(u64, &RowHead, Result<&PassiveFrame, &ReadAgainRefused>),
    ) -> u64 {
        let mut left = rows;
        let goes = |_: &RowHead| {
            let more = left > 0;
            left = left.saturating_sub(1);
            more
        };
        self.let_go_rows(source, goes, |going| {
            census.count(going);
            if let Some(read) = going.declaration() {
                declared(going.produced, going.head, read);
            }
        })
    }

    /// Let go of the messages at the front that `goes` says go of their heads, up
    /// to the first it does not, and say how many went: what a holder does with
    /// the messages of bytes it holds no more, which is no loss and no census counts.
    ///
    /// `declared` is handed each of them that carried a declaration, in order: its
    /// produced-index, its head and the message, or the refusal of one that could
    /// not be read again. No other row is decoded but a fragment, which the chains
    /// after it are numbered by, and a unit is read again once however many of its
    /// rows go: letting go costs what the rows left behind them and not what they
    /// carried.
    pub fn release_while(
        &mut self,
        source: &dyn UnitBytes,
        goes: impl FnMut(&RowHead) -> bool,
        mut declared: impl FnMut(u64, &RowHead, Result<&PassiveFrame, &ReadAgainRefused>),
    ) -> u64 {
        self.let_go_rows(source, goes, |going| {
            if let Some(read) = going.declaration() {
                declared(going.produced, going.head, read);
            }
        })
    }

    /// Take the rows at the front that `goes` says go out of the list, telling
    /// `left` of each before they do.
    fn let_go_rows(
        &mut self,
        source: &dyn UnitBytes,
        mut goes: impl FnMut(&RowHead) -> bool,
        mut left: impl FnMut(&Going<'_>),
    ) -> u64 {
        let first = self.first_produced();
        #[cfg(feature = "reassembly")]
        let chains = &mut self.chain_prefix;
        let mut leave = |going: &Going<'_>| {
            #[cfg(feature = "reassembly")]
            if let Some(Ok(frame)) = going.read {
                let _ = chains.observe(frame);
            }
            left(going);
        };
        let mut end = first;
        match &mut self.rows {
            Store::Held(log) => {
                for frame in log.iter_from(0) {
                    let head = RowHead::of(frame);
                    if !goes(&head) {
                        break;
                    }
                    leave(&Going::held(end, &head, frame));
                    end = end.saturating_add(1);
                }
            }
            Store::Indexed(index) => {
                let mut leavings = index.leavings.take();
                let rows = &*index;
                for (position, row) in rows.entries.iter_from(0).enumerate() {
                    match row.entry() {
                        Entry::Held => {
                            let Some(frame) = rows.held(position, first) else {
                                break;
                            };
                            let head = RowHead::of(frame);
                            if !goes(&head) {
                                break;
                            }
                            leave(&Going::held(end, &head, frame));
                        }
                        Entry::Unit(row) => {
                            let head = rows.unit_head(&row);
                            if !goes(&head) {
                                break;
                            }
                            let read = if row.leaves() {
                                let unit = row.unit_key(end);
                                leavings = leavings.filter(|kept| kept.unit == unit);
                                leavings
                                    .get_or_insert_with(|| {
                                        rows.leavings_of(row, position, first, source)
                                    })
                                    .take(end)
                                    .transpose()
                            } else {
                                None
                            };
                            leave(&Going {
                                produced: end,
                                head: &head,
                                read: read
                                    .as_ref()
                                    .map(|read| read.as_ref().map_err(|refused| *refused)),
                                declares: row.flags & DECLARES != 0,
                            });
                        }
                    }
                    end = end.saturating_add(1);
                }
                // What the unit the cut is in still leaves is not read again for the
                // rows of it that go later.
                let next = rows.entry(end.saturating_sub(first) as usize);
                index.leavings = leavings.filter(|kept| match next {
                    Some(Entry::Unit(row)) => row.unit_key(end) == kept.unit && !kept.is_spent(),
                    _ => false,
                });
            }
        }
        let gone = end.saturating_sub(first);
        if gone == 0 {
            return 0;
        }
        self.detach_chains(first..end, false, source);
        match &mut self.rows {
            Store::Held(log) => {
                for _ in first..end {
                    let _ = pop_held(log, &mut self.declared_in_log);
                }
            }
            Store::Indexed(index) => index.release(first, gone as usize),
        }
        self.forget_before(end);
        gone
    }

    /// Let go of what the list keeps beside its rows of those before `end`, which
    /// are gone.
    fn forget_before(&mut self, end: u64) {
        self.oldest.release_through(end.saturating_sub(1));
        #[cfg(feature = "reassembly")]
        {
            // The prefix fold is kept for the identities; the chains it sees end
            // were kept by the list's own fold when they ended.
            self.chain_prefix.ended.clear();
            // A row no longer held has no fact to be read, and an ended chain
            // whose every row is gone goes with its last row.
            self.chains.rows.release_before(end);
            self.chains.ended.release_before(end);
        }
        // A unit kept whole is let go with its last row.
        while let Some((&first, &(rows, _))) = self.whole_units.first_key_value() {
            if first.saturating_add(rows) > end {
                break;
            }
            if let Some((_, (_, bytes))) = self.whole_units.pop_first() {
                self.whole_body_bytes = self.whole_body_bytes.saturating_sub(bytes.len());
            }
        }
        let gone = self.whole_bodies.iter().take_while(|(row, _)| *row < end);
        let (went, packet) = gone.fold((0usize, None), |(went, _), (_, body)| {
            (went.saturating_add(body.bytes), Some(body.packet))
        });
        if let Some(packet) = packet {
            self.whole_bodies.remove_range(&0..&end);
            self.whole_body_bytes = self.whole_body_bytes.saturating_sub(went);
            // The last of them is of the unit the cut is in, whose first row held
            // names its bytes from here on.
            if self.whole_unit(end).is_some() {
                self.note_whole_unit(end, packet);
            }
        }
    }

    /// Messages held now: what was appended less what a bound discarded.
    #[inline]
    pub fn len(&self) -> usize {
        match &self.rows {
            Store::Held(log) => log.len(),
            Store::Indexed(index) => index.entries.len(),
        }
    }

    /// No message is held.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Restate where the messages from position `from` on stand on the wire:
    /// `restate` is handed each one's direction, anchor offset and end
    /// ([`PassiveFrame::stream_offset`], [`PassiveFrame::wire_end`]) and gives
    /// back the two it stands at instead.
    ///
    /// Open-debt item 924, step 4c — for units a layer below produced in a byte
    /// space of its own, which the report states in the space of the wire that
    /// carried them: a TLS flow's units are framed in the plaintext, and each
    /// stands where the record that carried it does. A message kept as an
    /// index entry is still read from where it was read (its locator does not
    /// move); its anchor takes the new offset, and its end is kept beside the
    /// entries, once per unit (`Index::wire_ends`, which is private). Every row of one unit
    /// must be given the same end, which a restatement by the unit's own
    /// coordinates does.
    pub fn restate_from(
        &mut self,
        from: usize,
        restate: &mut dyn FnMut(Direction, usize, Option<usize>) -> (usize, Option<usize>),
    ) {
        let first_produced = self.first_produced();
        match &mut self.rows {
            Store::Held(log) => {
                for frame in log.iter_mut_from(from) {
                    let (offset, end) =
                        restate(frame.direction, frame.stream_offset, frame.wire_end);
                    frame.stream_offset = offset;
                    frame.wire_end = end;
                }
            }
            Store::Indexed(index) => index.restate_from(first_produced, from, restate),
        }
    }

    /// Where in its source the oldest message of `direction` read from a
    /// byte stream begins being read, looked for among the first `within`
    /// messages held: what a holder that lets the front of that stream go must
    /// keep from. `None` when none of them is such a message of `direction`
    /// (it is kept whole, logged, or further back).
    ///
    /// Open-debt item 924, step 4c — asked of the list and not of a row's
    /// anchor, which a restated message ([`Self::restate_from`]) has moved into
    /// another space.
    pub fn oldest_source_offset(&self, direction: Direction, within: usize) -> Option<usize> {
        let Store::Indexed(index) = &self.rows else {
            return None;
        };
        index
            .entries
            .iter_from(0)
            .take(within)
            .filter_map(|entry| match entry.entry() {
                Entry::Unit(row) if row.direction() == direction => row.stream_dependence(),
                _ => None,
            })
            .next()
    }

    /// The oldest unit of `direction` the list still reads from its holder's
    /// stream: what a holder that lets that stream go a unit at a time takes
    /// over next ([`Self::keep_before`]). `None` when it reads none from there.
    ///
    /// Each row is passed at most once over the list's life, as in
    /// [`Self::oldest_body`].
    pub fn oldest_streamed_unit(&mut self, direction: Direction) -> Option<StreamedUnit> {
        let first_produced = self.first_produced();
        match &mut self.rows {
            Store::Held(_) => None,
            Store::Indexed(index) => index.oldest_streamed_unit(first_produced, direction),
        }
    }

    /// Take over the bytes of every unit of `direction` that begins before
    /// stream offset `offset`, from `source` while it still holds them.
    ///
    /// What a holder calls BEFORE it releases the bytes of `direction`'s stream
    /// that stand before `offset`: a message kept as an index entry is read
    /// again from those bytes, and one whose bytes are gone could not be. The
    /// bytes move, as they stand and once a unit, from the stream's keeping to
    /// the list's: they are counted there ([`Self::body_bytes`]) and are let go
    /// of there ([`Self::let_go_oldest_body`]). A list that keeps every message
    /// whole has nothing to do.
    ///
    /// Refused, with the units before the one it could not take taken, when
    /// `source` no longer holds a unit's bytes: the list and its source had
    /// already come apart, and such a row reads as no message from then on.
    pub fn keep_before(
        &mut self,
        direction: Direction,
        offset: usize,
        source: &dyn UnitBytes,
    ) -> Result<(), ReadAgainRefused> {
        let first_produced = self.first_produced();
        match &mut self.rows {
            Store::Indexed(index) => index.keep_before(first_produced, direction, offset, source),
            Store::Held(_) => Ok(()),
        }
    }

    /// The chains the fragments among `frames`, about to be appended from
    /// `produced` on, complete. A chain one of whose pieces is no longer held, or
    /// whose rows do not account for the message, is left out.
    #[cfg_attr(not(feature = "reassembly"), allow(unused_variables))]
    fn pieces_completed(&self, produced: u64, frames: &[PassiveFrame]) -> Vec<Completed> {
        #[cfg(feature = "reassembly")]
        {
            use crate::passive::Carried;
            let first_produced = self.first_produced();
            let mut completed = Vec::new();
            for (k, frame) in frames.iter().enumerate() {
                let Carried::Reassembled { joined, .. } = &frame.carried else {
                    continue;
                };
                let row = produced.saturating_add(k as u64);
                let whole = self.chain_of(row, frame).and_then(|fact| fact.placed);
                let accounts = whole.is_some_and(|last| {
                    last.offset.saturating_add(last.length) == joined.len() as u64
                });
                if !accounts {
                    continue;
                }
                let rows = &self.chains.rows;
                let chain = rows.get(row).and_then(|chain| chain.chain_id);
                let Some((chain_id, pieces)) = chain.zip(rows.pieces(row)) else {
                    continue;
                };
                if pieces.first().is_some_and(|piece| *piece >= first_produced) {
                    completed.push(Completed {
                        row,
                        chain_id,
                        pieces,
                        whole: joined.len(),
                    });
                }
            }
            completed
        }
        #[cfg(not(feature = "reassembly"))]
        {
            Vec::new()
        }
    }

    /// Stop reading the messages that the pieces at `rows` belong to from their
    /// pieces: those rows are about to go, or, with `let_go`, their bodies are.
    #[cfg_attr(not(feature = "reassembly"), allow(unused_variables))]
    fn detach_chains(&mut self, rows: core::ops::Range<u64>, let_go: bool, source: &dyn UnitBytes) {
        #[cfg(feature = "reassembly")]
        {
            let first_produced = self.first_produced();
            let Store::Indexed(index) = &mut self.rows else {
                return;
            };
            // A message held as a copy goes with the body of its last piece.
            if let_go {
                for row in rows.clone() {
                    index.detach(row, first_produced, true, source);
                }
            }
            let chains = &self.chains.rows;
            let pieces = (chains.place_of(rows.start)..).map_while(|at| chains.at(at));
            for (_, piece) in pieces.take_while(|(row, _)| *row < rows.end) {
                let completing = piece
                    .chain_id
                    .and_then(|chain| index.joins.completes.get(&chain).copied());
                // The message of a completing row that goes too goes with it.
                if let Some(last) = completing.filter(|last| let_go || *last >= rows.end) {
                    index.detach(last, first_produced, let_go, source);
                }
            }
        }
    }

    /// Bytes of message bodies the list itself holds and has not let go of: the
    /// units it logged or took over from a stream, the joined messages it holds
    /// a copy of, and the bodies of the rows it keeps as decoded frames. A unit
    /// read from its holder's stream or container is the holder's to count.
    pub fn body_bytes(&self) -> usize {
        let indexed = match &self.rows {
            Store::Held(_) => 0,
            Store::Indexed(index) => index.bodies,
        };
        indexed.saturating_add(self.whole_body_bytes)
    }

    /// Bytes the list itself holds of its messages beside their bodies, which only
    /// the rows' own discard gives back: what is left of a unit cut of its bodies,
    /// the declarations of the rows it keeps as decoded frames, and what the oldest
    /// unit was read again for while its rows go.
    pub fn rest_bytes(&self) -> usize {
        match &self.rows {
            Store::Held(_) => self.declared_in_log,
            Store::Indexed(index) => index.rest_bytes(),
        }
    }

    /// The packet the oldest body the list holds came in, `None` when it holds
    /// none ([`Self::body_bytes`]). `0`, the oldest there is, for a body whose
    /// packet the list was not told.
    ///
    /// Each row is passed at most once over the list's life, so asking after
    /// every append does not cost the rows held.
    pub fn oldest_body(&mut self) -> Option<u64> {
        self.find_oldest_body().map(|(packet, _)| packet)
    }

    /// [`Self::oldest_body`], with which body it is.
    fn find_oldest_body(&mut self) -> Option<(u64, OldestBody)> {
        let first_produced = self.first_produced();
        let whole = self
            .whole_bodies
            .iter()
            .next()
            .map(|(row, body)| (body.packet, OldestBody::Whole(*row)));
        let indexed = match &mut self.rows {
            Store::Held(_) => None,
            Store::Indexed(index) => index.oldest_body(first_produced),
        };
        // A tie goes to the row kept whole, the dearer of the two.
        match (whole, indexed) {
            (Some(whole), Some(indexed)) if indexed.0 < whole.0 => Some(indexed),
            (Some(whole), _) => Some(whole),
            (None, indexed) => indexed,
        }
    }

    /// Let go of the oldest body the list holds, keeping its rows: what a holder
    /// over its byte ceiling calls until it is under it. The rows read from then
    /// on with [`Body::LetGo`]; everything else of them reads as it did.
    ///
    /// `source` is where the list reads the bytes it does not keep itself (see
    /// [`Self::read`]). Nothing is let go of when the list holds no body, and
    /// [`Self::body_bytes`] is lower after every other call. The answer is zeroes
    /// also where what went was no row's own: the copy of a message whose pieces
    /// are counted at their rows, or a unit with no body in it.
    pub fn let_go_oldest_body(&mut self, source: &dyn UnitBytes) -> LetGoBodies {
        let first_produced = self.first_produced();
        match self.find_oldest_body() {
            None => LetGoBodies::default(),
            Some((_, OldestBody::Whole(row))) => self.let_go_whole(row),
            Some((_, oldest)) => {
                if let OldestBody::Unit(unit) = oldest {
                    let rows = self.unit_rows(unit);
                    self.detach_chains(rows, true, source);
                }
                match &mut self.rows {
                    Store::Held(_) => LetGoBodies::default(),
                    Store::Indexed(index) => index.let_go(first_produced, oldest, source),
                }
            }
        }
    }

    /// The rows held of the unit at `unit` ([`UnitRow::unit_key`]).
    fn unit_rows(&self, unit: u64) -> core::ops::Range<u64> {
        let first_produced = self.first_produced();
        let from = unit.max(first_produced);
        let end = match &self.rows {
            Store::Held(_) => from,
            Store::Indexed(index) => {
                let position =
                    usize::try_from(from.saturating_sub(first_produced)).unwrap_or(usize::MAX);
                first_produced.saturating_add(index.unit_end(position) as u64)
            }
        };
        from..end
    }

    /// Let go of the body of `row`, kept as a decoded frame, and of the bytes of
    /// the unit it was read from where the list keeps those.
    fn let_go_whole(&mut self, row: u64) -> LetGoBodies {
        let mut went = self.whole_bodies.remove(&row).map_or(0, |body| body.bytes);
        let unit = self
            .whole_units
            .range(..=row)
            .next_back()
            .filter(|(first, (rows, _))| row < first.saturating_add(*rows))
            .map(|(&first, _)| first);
        if let Some((_, bytes)) = unit.and_then(|first| self.whole_units.remove(&first)) {
            went = went.saturating_add(bytes.len());
        }
        self.whole_body_bytes = self.whole_body_bytes.saturating_sub(went);
        // The frames of a list with no entry sit in a log that is only read; the
        // map an index keeps them in can be written.
        let content = self.with_index(|index| {
            index
                .held
                .get_mut(&row)
                .map_or(0, PassiveFrame::let_go_of_body)
        });
        LetGoBodies::one(content)
    }

    /// The list as a reader reads it, with `source` the bytes of the messages
    /// it keeps as index entries.
    ///
    /// The source is the holder's: a flow's reassembled stream, or [`NoBytes`]
    /// for a list whose messages are all kept whole. A list cannot keep it
    /// itself, because the bytes belong to whatever framed the units and are
    /// released by it.
    #[inline]
    pub fn read<'a>(&'a self, source: &'a dyn UnitBytes) -> Messages<'a> {
        Messages {
            list: self,
            source,
            reading: Reading::Whole,
        }
    }
}

/// A unit a list reads from its holder's stream
/// ([`MessageList::oldest_streamed_unit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamedUnit {
    /// Where its rows stand ([`PassiveFrame::stream_offset`]), which a holder
    /// that keeps a plaintext beside its stream names a packet by.
    pub anchor: usize,
    /// Past the last byte it is read from, in the bytes it is read from.
    pub end: usize,
}

/// What letting go of a body took ([`MessageList::let_go_oldest_body`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[must_use = "a body let go must be counted, or its reader is told less than was lost"]
pub struct LetGoBodies {
    /// Rows whose content went.
    pub bodies: u64,
    /// Bytes of content that went. The pieces of a message joined out of several
    /// rows are counted at their own rows, and not again at the row they were
    /// joined for.
    pub bytes: u64,
}

impl LetGoBodies {
    /// One body of `bytes`, or none at all.
    fn one(bytes: u64) -> Self {
        Self {
            bodies: u64::from(bytes > 0),
            bytes,
        }
    }

    /// Add `other` to this.
    pub fn absorb(&mut self, other: Self) {
        self.bodies = self.bodies.saturating_add(other.bodies);
        self.bytes = self.bytes.saturating_add(other.bytes);
    }
}

/// A chain a fragment completed, and the rows it is read from.
#[derive(Debug)]
#[cfg_attr(not(feature = "reassembly"), allow(dead_code))]
struct Completed {
    /// The produced-index of the completing row.
    row: u64,
    /// [`ChainFact`]'s identity of the chain.
    chain_id: u64,
    /// The produced-indices of its pieces, in order, the completing row last.
    pieces: Vec<u64>,
    /// How long the message they join to is.
    whole: usize,
}

/// How much of a row a reader asks a list for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// All of it.
    Whole,
    /// All of it but a joined message that carries no declaration, which is left
    /// empty: a row on its way out leaves nothing else behind.
    Declarations,
    /// All of it but the end of the payload it ends in
    /// ([`Messages::by_front`]).
    #[cfg(feature = "dissect")]
    Front(Reach),
}

/// What a row kept as a decoded frame holds of a body.
#[derive(Debug, Clone, Copy)]
struct WholeBody {
    /// [`PassiveFrame::body_heap`].
    bytes: usize,
    /// The packet the row came in.
    packet: u64,
}

/// Which body of a list is its oldest, by what holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OldestBody {
    /// The row at this produced-index, kept as a decoded frame.
    Whole(u64),
    /// The unit whose first row is at this produced-index.
    Unit(u64),
    /// The joined message the row at this produced-index holds a copy of.
    #[cfg(feature = "reassembly")]
    Joined(u64),
}

/// Bytes a list holds a copy of, and the packet the first of them came in.
#[derive(Debug)]
struct Kept {
    bytes: Box<[u8]>,
    packet: u64,
}

/// Where a list reads the bytes of the framing units it keeps as index entries.
///
/// Open-debt item 924 (`docs/dissect-row-index.md`, D1): the holder of the
/// bytes answers, by stream coordinate, so a list keeps none of them.
pub trait UnitBytes {
    /// The bytes of `direction`'s stream from offset `from` up to `to`, or
    /// `None` when the source does not hold all of them.
    fn stream_bytes(&self, direction: Direction, from: usize, to: usize) -> Option<Cow<'_, [u8]>>;

    /// The capture the list's holder lends, which a datagram unit logged by
    /// its place there is read from ([`MessageList::push_datagram`]); `None`
    /// when the holder lends none.
    fn container(&self) -> Option<&dyn LentBytes> {
        None
    }

    /// The packet that carried the byte at `offset` of `direction`'s stream,
    /// where the holder can say: what orders a stream's bodies among those of
    /// other lists once the stream has let go of them.
    fn packet_of(&self, direction: Direction, offset: usize) -> Option<u64> {
        let _ = (direction, offset);
        None
    }

    /// The byte that stands in for each one of a body let go. No answer may
    /// depend on it: a holder's tests read with two and compare.
    fn filler(&self) -> u8 {
        0
    }
}

/// Why a message a list keeps as an index entry could not be read again: the list
/// and the source it reads the unit's bytes from have come apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadAgainRefused {
    /// The stream no longer holds bytes `from..to` of `direction`, the unit's.
    StreamGone {
        /// The direction whose stream it is.
        direction: Direction,
        /// The unit's first byte in it.
        from: usize,
        /// Past the unit's last byte.
        to: usize,
    },
    /// Neither the list's log nor the container its holder lends holds the
    /// `len` bytes of a datagram unit.
    LogGone {
        /// The unit's length.
        len: usize,
    },
    /// The unit's bytes read again into other records than its entries
    /// describe.
    ReadDifferently(crate::passive::RedecodeError),
    /// The entry names a reading context the list does not hold.
    NoContext,
    /// A piece of the message the row completed is no longer held, and neither is
    /// the message.
    PieceGone,
}

/// The stretches a unit joined out of several stands in, in order: never
/// none, so the first is there to say where the unit begins being read
/// ([`MessageList::push_datagram_in_frames`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stretches {
    first: StreamSpan,
    rest: Vec<StreamSpan>,
}

impl Stretches {
    /// `spans`, in order; `None` for no stretch at all.
    pub fn new(spans: Vec<StreamSpan>) -> Option<Self> {
        let mut spans = spans.into_iter();
        let first = spans.next()?;
        Some(Self {
            first,
            rest: spans.collect(),
        })
    }

    /// The first stretch.
    pub fn first(&self) -> StreamSpan {
        self.first
    }

    /// Every stretch, in order.
    fn into_vec(self) -> Vec<StreamSpan> {
        core::iter::once(self.first).chain(self.rest).collect()
    }
}

/// One stretch of a direction's reassembled stream that holds part of a unit's
/// bytes: the payload of one WebSocket frame, as it stands or masked by the four
/// bytes before it.
///
/// A unit joined out of several of them (a message fragmented into frames) is the
/// stretches read in order, which the list keeps per unit and not per row
/// ([`LogPlace::Frames`]); a unit that is one stretch needs no list
/// ([`LogPlace::Stream`], [`LogPlace::StreamMasked`]). Sixteen bytes, because a
/// fragmented message has as many as it has frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamSpan {
    /// Where the payload's first byte stands in the direction's stream.
    pub at: usize,
    /// How many bytes it is.
    pub len: u32,
    /// Whether the bytes in the stream are XORed with the four that stand just
    /// before them.
    pub masked: bool,
}

impl StreamSpan {
    /// The first stream offset the stretch needs: its payload, or, when it is
    /// masked, the key that stands before it.
    pub fn needs_from(&self) -> usize {
        if self.masked {
            self.at.saturating_sub(MASK_KEY_LEN)
        } else {
            self.at
        }
    }

    /// The stretch's bytes as `direction`'s stream holds them for `source`:
    /// borrowed as they stand, or, for a masked one, a copy that lives for the
    /// read. `None` when the stream no longer holds them (or the key).
    fn read<'a>(&self, direction: Direction, source: &'a dyn UnitBytes) -> Option<Cow<'a, [u8]>> {
        let len = self.len as usize;
        // A stretch of a stream: its end is an offset in it.
        let to = self.at.saturating_add(len);
        if !self.masked {
            return source.stream_bytes(direction, self.at, to);
        }
        let from = self.at.checked_sub(MASK_KEY_LEN)?;
        let wire = source.stream_bytes(direction, from, to)?;
        let (key, masked) = wire.split_first_chunk::<MASK_KEY_LEN>()?;
        Some(Cow::Owned(
            masked
                .iter()
                .zip(key.iter().cycle())
                .map(|(byte, key)| byte ^ key)
                .collect(),
        ))
    }
}

/// The source of a list that keeps every message whole, and so reads no bytes.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoBytes;

impl UnitBytes for NoBytes {
    fn stream_bytes(&self, _: Direction, _: usize, _: usize) -> Option<Cow<'_, [u8]>> {
        None
    }
}

/// The source of a list of datagrams: no stream, and the container its holder
/// lends, if any. The list keeps the rest of its units' bytes itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct Datagrams<'a> {
    /// What [`UnitBytes::container`] answers.
    pub container: Option<&'a dyn LentBytes>,
}

impl UnitBytes for Datagrams<'_> {
    fn stream_bytes(&self, _: Direction, _: usize, _: usize) -> Option<Cow<'_, [u8]>> {
        None
    }

    fn container(&self) -> Option<&dyn LentBytes> {
        self.container
    }
}

/// How a [`MessageList`] keeps its rows.
#[derive(Debug)]
enum Store {
    /// Every row as its decoded frame. A list starts here, and stays here until
    /// a unit it is handed can be read again from its bytes; a list whose units
    /// a layer below decrypted (TLS) is never handed one.
    Held(ChunkLog<PassiveFrame>),
    /// Rows as index entries, read again on demand (see [`Index`]). Boxed, so a
    /// list that keeps its frames does not carry the index's size.
    Indexed(Box<Index>),
}

impl Default for Store {
    fn default() -> Self {
        Store::Held(ChunkLog::new())
    }
}

/// The rows of a list that keeps its units as index entries.
///
/// Open-debt item 924, steps 4b and 4c (`docs/dissect-row-index.md`, D2, D3
/// and D8). One entry per row, in row order. An entry says where its unit's
/// bytes lie (a range of its direction's stream, or a place in the unit log) and
/// what the first reading knew that the unit's bytes do not; [`redecode_unit`]
/// makes the row again from those. The few facts most
/// rows do not have (an SN verdict other than continuous, a fragment's fate, a
/// resynchronisation) are kept apart, by produced-index, and the context a unit
/// was read in is kept once per change.
///
/// A row whose unit cannot be read that way is kept whole beside the entries,
/// so one list can hold both. A unit whose bytes its source is about to release
/// stays an entry, and the index takes the bytes over ([`MessageList::keep_before`]).
///
/// The bytes of a body are in one place at a time: the holder's stream or
/// container, the unit log, [`Self::kept`], or, for a joined message whose
/// pieces have begun to go, [`Joins::own`]. [`Self::skeletons`] is what stays
/// when they are let go.
#[derive(Debug, Default)]
struct Index {
    /// One per row, oldest first.
    entries: UnitRows,
    /// The units whose entries are logged ([`LOGGED`]): a copy of each one's
    /// bytes, in the order they were logged, or its place in the container the
    /// list's holder lends. A unit's copy goes when a discard takes the unit's
    /// last row ([`Self::release`]).
    log: UnitLog,
    /// The frames of the rows kept whole, by produced-index. Few: a list keeps
    /// a row whole only where it cannot read it again.
    held: SortedChunks<u64, PassiveFrame>,
    /// The units ([`KEPT`]) whose bytes a stream let go of and the index took
    /// over, by the produced-index of the unit's first row.
    kept: SortedChunks<u64, Kept>,
    /// The units ([`KEPT`]) whose bodies were let go, by the same key.
    skeletons: SortedChunks<u64, Skeleton>,
    /// The produced-index below which no unit's bytes are in the log any more:
    /// where the search for the oldest logged body resumes.
    logged_from: u64,
    /// Entries the walks behind [`Self::kept_below`] and [`Self::logged_from`]
    /// looked at: what says that letting go costs each row once.
    #[cfg(test)]
    walked: u64,
    /// Bytes of the bodies the index holds and has not let go of: the units
    /// logged by copy, [`Self::kept`] and [`Joins::own`].
    bodies: usize,
    /// Bytes [`Self::skeletons`] hold.
    skeleton_bytes: usize,
    /// Bytes the declarations of [`Self::held`] hold
    /// ([`PassiveFrame::declared_heap`]).
    declared_bytes: usize,
    /// How each joined message is read.
    #[cfg(feature = "reassembly")]
    joins: Joins,
    /// Per direction, the produced-index below which no row of that direction
    /// is read from its stream any more: where [`Self::keep_before`] resumes, so
    /// a source that releases bytes on every packet does not walk the rows it
    /// already let go of.
    kept_below: [u64; 2],
    /// The context each unit was read in, each value once, in the order the
    /// units were read; a [`UnitRow`] names one by place. A context changes only
    /// at a handshake message, so this stays a few long.
    contexts: Vec<FlowContext>,
    /// The facts few rows have, by the row's produced-index
    /// ([`SortedChunks`]: the keys arrive in order and leave from the front).
    sparse: SortedChunks<u64, Sparse>,
    /// What each fragment row came to, apart from [`Self::sparse`] because every
    /// fragment has one and it is three bytes.
    #[cfg(feature = "reassembly")]
    fates: SortedChunks<u64, FateClass>,
    /// The facts of the rows of the OLDEST unit a discard has already taken,
    /// while rows of that unit are still held: what reading those rows again
    /// needs and no entry holds any more. Empty otherwise. Only the oldest unit
    /// can be cut, because rows are discarded from the front.
    cut: Vec<MessageFacts>,
    /// The resynchronisation the cut unit's first row carried.
    cut_resync: Option<StreamResync>,
    /// What the rows still held of the unit the cut is in leave when they go, where
    /// a row of it that went was read again for what it left.
    leavings: Option<Leavings>,
    /// Where each unit whose end is not its bytes' ends on the wire
    /// ([`PassiveFrame::wire_end`] of its records), by [`UnitRow::end_key`]: a
    /// unit a layer below framed (a WebSocket message) or decrypted (a TLS
    /// record's plaintext) ends where the layer's own unit does. Kept once per
    /// unit for the rows flagged [`WIRE_END`], a flagged row with no end here
    /// has none, and the unit's last row lets it go.
    wire_ends: SortedChunks<(u16, u64), u64>,
    /// The stretches of the stream each unit joined out of several of them is read
    /// from ([`LogPlace::Frames`]), by [`UnitRow::end_key`], once per unit; the
    /// unit's last row lets them go, as it does the unit's end. A unit that is one
    /// stretch has none here.
    spans: SortedChunks<(u16, u64), Vec<StreamSpan>>,
}

/// What a [`MessageList`] holds on the heap, by structure (open-debt item 924,
/// D7): the memory report the capture layer sums over its lists.
///
/// Only the structures that follow the row count are named, and `small` is the
/// rest of the index (the contexts, the cut unit), which does not. A figure is
/// bytes allocated and not bytes used, because the first is what the process
/// holds. Every figure is exact (a capacity times an element); see
/// [`crate::heap_account`] for why none is a model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListMemory {
    /// The rows: 48-byte entries when the list is an index, else each row's
    /// decoded frame as the slot it sits in (what a frame owns beyond its slot is
    /// not counted).
    pub rows: usize,
    /// The units' bytes the list keeps: copies, the bytes a stream let go of and
    /// the list took over, and what stays of a unit whose bodies were let go (a
    /// unit in a lent container costs nothing here).
    pub unit_log: usize,
    /// The rows kept whole beside the entries, as the chunks of their map allocated
    /// them, and what each holds of a body.
    pub whole_rows: usize,
    /// The facts few rows have (a sequence gap's count, a fragment's fate, a
    /// resynchronisation) and the stretches of the stream a fragmented message is
    /// read from, as the log that holds them allocated them.
    pub sparse: usize,
    /// Where units a layer below framed end, as the chunks of their map allocated
    /// them.
    pub wire_ends: usize,
    /// How the messages that completed a fragment chain are read back: the rows
    /// their pieces are in, and a joined copy where a piece's row is gone. A
    /// message whose pieces are all held is joined as it is read and costs only
    /// their places.
    pub joined: usize,
    /// The chain each fragment row belongs to, what became of it and where it sat
    /// in it, by row (as the chunks of its packed columns allocated them), the
    /// chains that ended without closing while a row of theirs is held (their
    /// columns, and the suffixes of the keys their heads name), and the chains
    /// still open. Kept by every list that has seen a fragment, whether it keeps
    /// its rows as entries or whole.
    pub chains: usize,
    /// The rest of the index, which does not follow the row count, and the runs
    /// that keep the list's earliest instant, which follow the times the clock
    /// stepped back or was absent and not the rows.
    pub small: usize,
}

impl ListMemory {
    /// Every structure's bytes together.
    pub fn total(&self) -> usize {
        bytes_of([
            self.rows,
            self.unit_log,
            self.whole_rows,
            self.sparse,
            self.wire_ends,
            self.joined,
            self.chains,
            self.small,
        ])
    }

    /// This report and `other` added field by field, for a holder of many lists.
    pub fn plus(&self, other: &Self) -> Self {
        Self {
            rows: self.rows.saturating_add(other.rows),
            unit_log: self.unit_log.saturating_add(other.unit_log),
            whole_rows: self.whole_rows.saturating_add(other.whole_rows),
            sparse: self.sparse.saturating_add(other.sparse),
            wire_ends: self.wire_ends.saturating_add(other.wire_ends),
            joined: self.joined.saturating_add(other.joined),
            chains: self.chains.saturating_add(other.chains),
            small: self.small.saturating_add(other.small),
        }
    }
}

impl Index {
    /// Bytes the fragment fates hold, and the joins of the chains that completed.
    #[cfg(feature = "reassembly")]
    fn fate_bytes(&self) -> (usize, usize) {
        (self.fates.allocated_bytes(), self.joins.allocated_bytes())
    }

    /// Without reassembly no row has a fate to hold.
    #[cfg(not(feature = "reassembly"))]
    fn fate_bytes(&self) -> (usize, usize) {
        (0, 0)
    }

    /// What the index holds on the heap.
    fn memory(&self) -> ListMemory {
        let (fates, joined) = self.fate_bytes();
        ListMemory {
            rows: self.entries.allocated_bytes(),
            unit_log: bytes_of([
                self.log.allocated(),
                self.kept.allocated_bytes(),
                bytes_of(self.kept.values().map(|unit| unit.bytes.len())),
                self.skeletons.allocated_bytes(),
                bytes_of(self.skeletons.values().map(Skeleton::allocated_bytes)),
            ]),
            whole_rows: self
                .held
                .allocated_bytes()
                .saturating_add(self.declared_bytes),
            sparse: bytes_of([
                self.sparse.allocated_bytes(),
                fates,
                self.spans.allocated_bytes(),
                bytes_of(self.spans.values().map(crate::heap_account::vec_bytes)),
            ]),
            wire_ends: self.wire_ends.allocated_bytes(),
            joined,
            // The list's, which owns the chain facts and adds them.
            chains: 0,
            small: bytes_of([
                crate::heap_account::vec_bytes(&self.contexts),
                crate::heap_account::vec_bytes(&self.cut),
                self.leavings.as_ref().map_or(0, Leavings::allocated_bytes),
            ]),
        }
    }
}

impl MessageList {
    /// What the chain facts of the list hold: what the fold made of every
    /// fragment row, the chains that ended without closing while a row of theirs
    /// is held, and the two folds (the list's, and the one the discarded rows
    /// left), with the chains each has open.
    #[cfg(feature = "reassembly")]
    fn chain_bytes(&self) -> usize {
        bytes_of([
            self.chains.rows.allocated_bytes(),
            self.chains.ended.allocated_bytes(),
            self.chains.fold.allocated_bytes(),
            self.chain_prefix.allocated_bytes(),
        ])
    }

    /// Without reassembly no fragment is read and no chain is counted.
    #[cfg(not(feature = "reassembly"))]
    fn chain_bytes(&self) -> usize {
        0
    }

    /// The lowest capture offset at or above `from` among the units this list
    /// reads from the capture its holder lends ([`LogPlace::Container`]), or
    /// `None` when it reads none from there: what says which of a capture's
    /// containers the holder still needs. A pass over the rows held.
    ///
    /// `from` is where the oldest container the holder still lends begins: a
    /// place before it reads nothing, so it holds no container back.
    pub fn oldest_lent_place(&self, from: usize) -> Option<usize> {
        let Store::Indexed(index) = &self.rows else {
            return None;
        };
        index
            .entries
            .iter_from(0)
            .filter(UnitRow::logged)
            .filter_map(|row| LogPlace::of(row.locator).in_container())
            .filter(|at| *at >= from)
            .min()
    }

    /// What the list holds on the heap, by structure.
    pub fn memory(&self) -> ListMemory {
        let held = match &self.rows {
            Store::Held(frames) => ListMemory {
                rows: frames.allocated_bytes(),
                whole_rows: self.declared_in_log,
                ..ListMemory::default()
            },
            Store::Indexed(index) => index.memory(),
        };
        let whole_bodies = bytes_of(self.whole_bodies.values().map(|body| body.bytes))
            .saturating_add(self.whole_bodies.allocated_bytes());
        ListMemory {
            whole_rows: held.whole_rows.saturating_add(whole_bodies),
            chains: self.chain_bytes(),
            small: held.small.saturating_add(self.oldest.allocated_bytes()),
            // The bytes of the units kept whole are units' bytes the list keeps.
            unit_log: held.unit_log.saturating_add(bytes_of(
                self.whole_units.values().map(|(_, bytes)| bytes.len()),
            )),
            ..held
        }
    }
}

/// One row of an [`Index`], as its [`UnitRow`] says.
#[derive(Debug, Clone, Copy)]
enum Entry {
    /// Kept whole, in [`Index::held`].
    Held,
    /// Read again from its unit's bytes.
    Unit(UnitRow),
}

/// What an [`Index`] keeps of a row: where its unit's bytes lie, where the row
/// sits in the unit, and what the first reading knew that the unit's bytes do
/// not say. 48 bytes, against a decoded frame's 424 and what it owns.
///
/// One layout for every row (open-debt item 924, D8): a row kept whole is the
/// [`HELD`] flag on it rather than an enum around it, whose tag would cost a
/// word on every row, and a row of a datagram unit differs from one of a
/// stream unit only in what its [`Self::locator`] counts ([`LOGGED`]).
#[derive(Debug, Clone, Copy)]
struct UnitRow {
    /// [`PassiveFrame::stream_offset`] of the unit: its length prefix in its
    /// direction's stream, or the index of the packet that carried a datagram.
    anchor: u64,
    /// Where the unit's body is: its first byte in its direction's stream, or,
    /// with [`LOGGED`] set, its place in the unit log ([`LogPlace`]).
    locator: u64,
    /// The capture instant of the row's first byte, when [`TIMED`] is set.
    observed_at_ns: u64,
    /// [`PassiveFrame::unit_len`]: the unit's length as read, which for an lz4
    /// batch is the length decompressed.
    unit_len: u32,
    /// The unit's length on the wire, past its prefix.
    wire_len: u32,
    /// [`PassiveFrame::unit_offset`].
    unit_offset: u32,
    /// [`PassiveFrame::batch_index`].
    batch_index: u32,
    /// The context the unit was read in, by its place in [`Index::contexts`].
    context: u32,
    /// [`PassiveFrame::prefix_width`].
    prefix_width: u8,
    /// [`RowHead::kind`].
    kind: u8,
    /// The flags below.
    flags: u16,
}

/// The row travelled [`Direction::B`].
const SIDE_B: u16 = 1;
/// [`UnitRow::observed_at_ns`] is an instant.
const TIMED: u16 = 1 << 1;
/// [`PassiveFrame::exceeds_negotiated_batch`].
const OVER_BATCH: u16 = 1 << 2;
/// The row carries a resynchronisation ([`Sparse::resync`]).
const AFTER_RESYNC: u16 = 1 << 3;
/// The row was read out of an lz4 batch ([`PassiveFrame::decompressed`]).
const DECOMPRESSED: u16 = 1 << 4;
/// The row is a fragment with a fate, which is in [`Index::fates`]. (Bit 5
/// was the flag for a `SnVerdict::Continuous` row, which the SN class
/// (`SN_SHIFT`) now holds with every other verdict that carries no number.)
const FRAGMENT: u16 = 1 << 5;
/// The row's unit is read from bytes the index holds ([`Index::kept`],
/// [`Index::skeletons`]), wherever its locator says it stood.
const KEPT: u16 = 1 << 14;
/// [`Index::sparse`] holds facts for this row.
const SPARSE: u16 = 1 << 6;
/// The row is kept whole, in [`Index::held`]; no other field means anything.
const HELD: u16 = 1 << 7;
/// The row's unit is a datagram: its anchor is a packet index and its locator a
/// place in the unit log.
const LOGGED: u16 = 1 << 8;
/// The datagram's link carries no handshake ([`LinkHandshake::Absent`]).
///
/// Kept so a datagram is read again with the input it was first read with, and
/// one reachable state needs it: a JOIN. The walk reads the flag to judge a
/// message inadmissible on its link, and an inadmissible row is kept whole, so
/// a JOIN that is an entry is one read where there is no handshake, which folds
/// the ring its sender states; read again as if the link had one, it would be
/// inadmissible, fold nothing, and leave the rows behind it in its unit read in
/// another context. The flag's other use, looking for a batch header, cannot
/// make the readings differ: only an InitAck folded on the link turns one on,
/// and a link without a handshake folds none.
const NO_HANDSHAKE: u16 = 1 << 9;
/// The row's end on the wire is the index's to say ([`Index::wire_ends`]), not
/// the end of its bytes: a WebSocket message's last frame, the TLS record that
/// carried a unit's last plaintext byte.
const WIRE_END: u16 = 1 << 10;
/// The row's message carried a declaration ([`PassiveFrame::declares`]): what a
/// row on its way out is read again for.
const DECLARES: u16 = 1 << 15;

/// Where the unit of the rows [`Index::push_unit`] is handed lies.
#[derive(Debug, Clone, Copy)]
enum Locus {
    /// In its direction's stream, where its rows' coordinates say.
    Streamed,
    /// In the unit log.
    Logged {
        place: LogPlace,
        /// The unit's length.
        len: usize,
        /// The link's handshake, which a datagram's reading depends on.
        handshake: LinkHandshake,
        /// Where the unit ends in the stream a layer below carried it in, when
        /// one did.
        wire_end: Option<usize>,
    },
}

/// Where in [`UnitRow::flags`] the row's SN verdict class is kept: three bits.
///
/// Open-debt item 924, step 5. A verdict used to be in [`Index::sparse`] unless it
/// was `Continuous`, on the argument that most rows are. A capture that began
/// after the handshake has no ring to measure a step against, so EVERY frame of
/// it is [`SnVerdict::WithoutResolution`] (and a tap that attaches to a running
/// session is exactly that capture), and every row was in the map, at about 90
/// bytes. Five of the seven verdicts carry no number, so they are a class here;
/// only a `Gap` and a `Reordered`, which name a hole and its counts, are kept
/// in the map.
const SN_SHIFT: u16 = 11;
/// The bits of [`UnitRow::flags`] that hold the SN class.
const SN_MASK: u16 = 0b111 << SN_SHIFT;

/// The class of a frame's SN verdict, and the part of it that does not fit in the
/// class: `None` for the rows with no verdict (a handshake message is not
/// numbered).
fn sn_class(verdict: Option<SnVerdict>) -> (u16, Option<SnVerdict>) {
    match verdict {
        None => (0, None),
        Some(SnVerdict::Continuous) => (1, None),
        Some(SnVerdict::WithoutResolution) => (2, None),
        Some(SnVerdict::Baseline) => (3, None),
        Some(SnVerdict::Duplicate) => (4, None),
        Some(SnVerdict::OutOfWindow) => (5, None),
        Some(gap @ SnVerdict::Gap { .. }) => (6, Some(gap)),
        Some(late @ SnVerdict::Reordered { .. }) => (7, Some(late)),
    }
}

/// The verdict a class stands for: `gap` is the map's, read for the two
/// classes whose verdicts have numbers.
fn sn_verdict_of(class: u16, gap: Option<SnVerdict>) -> Option<SnVerdict> {
    match class {
        0 => None,
        1 => Some(SnVerdict::Continuous),
        2 => Some(SnVerdict::WithoutResolution),
        3 => Some(SnVerdict::Baseline),
        4 => Some(SnVerdict::Duplicate),
        5 => Some(SnVerdict::OutOfWindow),
        _ => gap,
    }
}

/// The facts few rows have, and that are small.
///
/// A fragment's fate is not here: it owns a buffer when its chain completed, and a
/// slot that has to hold that costs 88 bytes for every row that has a fate, which
/// was the dearest thing a fragment row cost. See [`Index::fates`].
#[derive(Debug, Clone, Default)]
struct Sparse {
    /// An SN verdict that has numbers to keep: a [`SnVerdict::Gap`] or a
    /// [`SnVerdict::Reordered`].
    sn_verdict: Option<SnVerdict>,
    /// The resynchronisation a unit's first row carried.
    resync: Option<StreamResync>,
    /// The other open chain a fragment row ended ([`MessageFacts::displaced`]).
    #[cfg(feature = "reassembly")]
    displaced: Option<crate::reassembly_dispatch::DisplacedChain>,
}

impl Sparse {
    fn has_any(&self) -> bool {
        #[cfg(feature = "reassembly")]
        let displaced = self.displaced.is_some();
        #[cfg(not(feature = "reassembly"))]
        let displaced = false;
        self.sn_verdict.is_some() || self.resync.is_some() || displaced
    }
}

/// What a fragment row's fate is, without the bytes of a chain it completed,
/// which [`Joins`] reads.
#[cfg(feature = "reassembly")]
#[derive(Debug, Clone, Copy)]
enum FateClass {
    /// The chain completed here.
    Joined,
    /// The flow had no sequence ring, so the chain could not be followed.
    WithoutResolution,
    /// The chain went on, or ended, as the router's outcome says.
    Pending(IngestOutcome),
}

#[cfg(feature = "reassembly")]
impl FateClass {
    fn of(fate: &FragmentFate) -> Self {
        match fate {
            FragmentFate::Joined(_) => Self::Joined,
            FragmentFate::WithoutResolution => Self::WithoutResolution,
            FragmentFate::Pending(outcome) => Self::Pending(*outcome),
        }
    }

    /// The fate, with `joined` the message where the chain completed.
    fn with(self, joined: Vec<u8>) -> FragmentFate {
        match self {
            Self::Joined => FragmentFate::Joined(joined),
            Self::WithoutResolution => FragmentFate::WithoutResolution,
            Self::Pending(outcome) => FragmentFate::Pending(outcome),
        }
    }
}

/// How the message a chain completed is read back, by the row that completed it.
///
/// Its bytes are its pieces', which are at their own rows, so it is joined out of
/// them as it is read and no copy is kept. A piece's row can go before the
/// completing one does (a list lets rows go from the front), and the message
/// is copied then, once; a piece's body can be let go, and what is kept then is
/// the message without its bodies.
#[cfg(feature = "reassembly")]
#[derive(Debug, Default)]
struct Joins {
    /// The rows the pieces are in, in order, the completing row last.
    pieces: SortedChunks<u64, Completed>,
    /// The completing row of each chain read from its pieces, by the chain.
    completes: SortedChunks<u64, u64>,
    /// The messages held as a copy.
    own: SortedChunks<u64, Kept>,
    /// The messages whose bodies were let go.
    skeletons: SortedChunks<u64, Skeleton>,
    /// Bytes [`Self::skeletons`] hold.
    skeleton_bytes: usize,
}

#[cfg(feature = "reassembly")]
impl Joins {
    /// How long the message `row` completed is, whatever holds it.
    #[cfg(feature = "dissect")]
    fn len_of(&self, row: u64) -> Option<usize> {
        if let Some(own) = self.own.get(&row) {
            return Some(own.bytes.len());
        }
        if let Some(skeleton) = self.skeletons.get(&row) {
            return Some(skeleton.len());
        }
        self.pieces.get(&row).map(|completed| completed.whole)
    }

    /// Forget how the message `row` completed is read: the row goes. Says how
    /// many bytes of body went with it.
    fn forget(&mut self, row: u64) -> usize {
        if let Some(completed) = self.pieces.remove(&row) {
            let completing = self.completes.remove(&completed.chain_id);
            debug_assert_eq!(completing, Some(row), "a chain completes in one row");
        }
        // A message cut of its bodies has none: they were counted as they went.
        if let Some(cut) = self.skeletons.remove(&row) {
            self.skeleton_bytes = self.skeleton_bytes.saturating_sub(cut.allocated_bytes());
        }
        self.own.remove(&row).map_or(0, |own| own.bytes.len())
    }

    /// [`Self::forget`] of every row before `end`.
    fn forget_before(&mut self, end: u64) -> usize {
        let mut went: usize = 0;
        loop {
            let first = [
                self.pieces.iter().next().map(|(row, _)| *row),
                self.own.iter().next().map(|(row, _)| *row),
                self.skeletons.iter().next().map(|(row, _)| *row),
            ];
            let Some(row) = first.into_iter().flatten().min().filter(|row| *row < end) else {
                return went;
            };
            went = went.saturating_add(self.forget(row));
        }
    }

    fn allocated_bytes(&self) -> usize {
        bytes_of([
            self.pieces.allocated_bytes(),
            bytes_of(self.pieces.values().map(|completed| {
                completed
                    .pieces
                    .capacity()
                    .saturating_mul(core::mem::size_of::<u64>())
            })),
            self.completes.allocated_bytes(),
            self.own.allocated_bytes(),
            bytes_of(self.own.values().map(|own| own.bytes.len())),
            self.skeletons.allocated_bytes(),
            bytes_of(self.skeletons.values().map(Skeleton::allocated_bytes)),
        ])
    }
}

/// What a fragment came to, as a row's first reading hands it over: the fate when
/// the build reads fragments, and no value when it does not.
#[cfg(feature = "reassembly")]
type Fate = FragmentFate;
#[cfg(not(feature = "reassembly"))]
type Fate = core::convert::Infallible;

/// The columns of a [`UnitRow`] in the order [`UnitRows`] keeps them, and how each
/// is kept (open-debt item 924, D10): the positions, the instant and the context
/// rise from one row to the next, so a chunk keeps what each moves and not what it
/// is; the rest are as narrow as they are.
const COLUMN_KINDS: [Kind; 11] = [
    Kind::Rising, // anchor
    Kind::Rising, // locator
    Kind::Rising, // observed_at_ns
    Kind::Plain,  // unit_len
    Kind::Plain,  // wire_len
    Kind::Plain,  // unit_offset
    Kind::Plain,  // batch_index
    Kind::Rising, // context
    Kind::Plain,  // prefix_width
    Kind::Plain,  // kind
    Kind::Plain,  // flags
];

/// The place of [`UnitRow::flags`] among the columns.
const FLAGS_COLUMN: usize = 10;

/// An [`Index`]'s rows, one [`UnitRow`] each, kept as the columns a reader cannot
/// recompute and no wider than they need to be.
///
/// A [`UnitRow`] is 48 bytes of machine words, most of them zeros: a unit's length
/// of 64 is in a word, a flag word that never passes 2^12 is in a word, and an
/// anchor 1.5 MB into a stream is in a word. The log keeps a row as a few bytes a
/// column (see [`crate::column_log`]), and hands a [`UnitRow`] back by value.
#[derive(Debug)]
struct UnitRows {
    log: ColumnLog<11>,
}

impl Default for UnitRows {
    fn default() -> Self {
        Self {
            log: ColumnLog::new(COLUMN_KINDS),
        }
    }
}

impl UnitRows {
    fn len(&self) -> usize {
        self.log.len()
    }

    fn allocated_bytes(&self) -> usize {
        self.log.allocated_bytes()
    }

    fn push_back(&mut self, row: UnitRow) {
        self.log.push_back(row.columns());
    }

    /// Append a row kept whole. No other field of it means anything, so the
    /// columns that rise repeat the row before's, and the row costs the least a row
    /// can and cannot end a chunk.
    fn push_held(&mut self) {
        let mut columns = UnitRow::HELD_ROW.columns();
        if let Some(last) = self.log.back() {
            for (column, (kind, last)) in columns.iter_mut().zip(COLUMN_KINDS.iter().zip(last)) {
                if *kind == Kind::Rising {
                    *column = last;
                }
            }
        }
        self.log.push_back(columns);
    }

    fn get(&self, index: usize) -> Option<UnitRow> {
        self.log.get(index).map(UnitRow::from_columns)
    }

    fn set(&mut self, index: usize, row: UnitRow) -> bool {
        self.log.set(index, row.columns())
    }

    /// Say the unit of the row at `index` is read from the index's own bytes now
    /// ([`KEPT`]).
    fn keep(&mut self, index: usize) {
        if let Some(mut columns) = self.log.get(index) {
            columns[FLAGS_COLUMN] |= u64::from(KEPT);
            let _ = self.log.set(index, columns);
        }
    }

    /// Say the row at `index` is kept whole now. Its other fields mean nothing
    /// from here on, and are left as they are.
    fn hold(&mut self, index: usize) {
        if let Some(mut columns) = self.log.get(index) {
            columns[FLAGS_COLUMN] = u64::from(HELD);
            let _ = self.log.set(index, columns);
        }
    }

    fn release(&mut self, rows: usize) {
        self.log.release(rows);
    }

    fn iter_from(&self, from: usize) -> impl Iterator<Item = UnitRow> + '_ {
        self.log.iter_from(from).map(UnitRow::from_columns)
    }
}

impl UnitRow {
    /// The row's fields as [`UnitRows`] keeps them, in the order [`COLUMN_KINDS`]
    /// names.
    fn columns(&self) -> [u64; 11] {
        [
            self.anchor,
            self.locator,
            self.observed_at_ns,
            u64::from(self.unit_len),
            u64::from(self.wire_len),
            u64::from(self.unit_offset),
            u64::from(self.batch_index),
            u64::from(self.context),
            u64::from(self.prefix_width),
            u64::from(self.kind),
            u64::from(self.flags),
        ]
    }

    /// The row [`Self::columns`] came from.
    fn from_columns(columns: [u64; 11]) -> Self {
        Self {
            anchor: columns[0],
            locator: columns[1],
            observed_at_ns: columns[2],
            unit_len: columns[3] as u32,
            wire_len: columns[4] as u32,
            unit_offset: columns[5] as u32,
            batch_index: columns[6] as u32,
            context: columns[7] as u32,
            prefix_width: columns[8] as u8,
            kind: columns[9] as u8,
            flags: columns[10] as u16,
        }
    }

    /// The row of a message kept whole.
    const HELD_ROW: Self = Self {
        anchor: 0,
        locator: 0,
        observed_at_ns: 0,
        unit_len: 0,
        wire_len: 0,
        unit_offset: 0,
        batch_index: 0,
        context: 0,
        prefix_width: 0,
        kind: 0,
        flags: HELD,
    };

    /// What the row is.
    fn entry(self) -> Entry {
        if self.flags & HELD != 0 {
            Entry::Held
        } else {
            Entry::Unit(self)
        }
    }

    /// The coordinates every entry's fields must hold, whatever its unit.
    fn fits(frame: &PassiveFrame) -> bool {
        let fits = |n: usize| u32::try_from(n).is_ok();
        !frame.inadmissible_on_link
            && u8::try_from(frame.prefix_width).is_ok()
            && fits(frame.unit_len)
            && fits(frame.unit_offset)
            && fits(frame.batch_index)
    }

    /// Whether `frame` is a row an entry can stand for read off a byte stream
    /// (whose unit can be read again from the stream, on a link that carries a
    /// handshake).
    fn can_hold_streamed(frame: &PassiveFrame) -> bool {
        Self::fits(frame)
            && frame.offset_space == OffsetSpace::StreamBytes
            && frame
                .wire_end
                .and_then(|end| {
                    end.checked_sub(frame.stream_offset.saturating_add(frame.prefix_width))
                })
                .is_some_and(|n| u32::try_from(n).is_ok())
    }

    /// Whether `frame` is a row an entry can stand for read out of a datagram:
    /// anchored at a packet, with no prefix, which is what the walk writes for
    /// a datagram and what an entry gives back. An end it has is its unit's,
    /// which the unit's entries keep apart ([`Index::wire_ends`]).
    fn can_hold_logged(frame: &PassiveFrame) -> bool {
        Self::fits(frame)
            && frame.offset_space == OffsetSpace::PacketIndex
            && frame.prefix_width == 0
    }

    /// The entry for `frame`, of a unit lying where `locus` says, read in the
    /// context at `context`, and the facts it keeps apart. `frame` passed the
    /// `can_hold` of its locus.
    fn of(frame: &PassiveFrame, locus: Locus, context: u32) -> (Self, Sparse, Option<Fate>) {
        let narrow = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let facts = MessageFacts::of(frame);
        let (locator, wire_len, mut flags) = match locus {
            Locus::Streamed => {
                // `can_hold_streamed` held the end to at or past the body.
                let body = frame.stream_offset.saturating_add(frame.prefix_width);
                (
                    body as u64,
                    frame.wire_end.unwrap_or(body).saturating_sub(body),
                    0,
                )
            }
            Locus::Logged {
                place,
                len,
                handshake,
                wire_end,
            } => {
                let mut flags = LOGGED;
                if handshake == LinkHandshake::Absent {
                    flags |= NO_HANDSHAKE;
                }
                if wire_end.is_some() {
                    flags |= WIRE_END;
                }
                (place.locator(), len, flags)
            }
        };
        if frame.direction == Direction::B {
            flags |= SIDE_B;
        }
        if frame.observed_at_ns.is_some() {
            flags |= TIMED;
        }
        if frame.exceeds_negotiated_batch {
            flags |= OVER_BATCH;
        }
        if frame.resync.is_some() {
            flags |= AFTER_RESYNC;
        }
        if frame.decompressed.is_some() {
            flags |= DECOMPRESSED;
        }
        #[cfg(feature = "reassembly")]
        let fate: Option<Fate> = facts.fragment;
        #[cfg(not(feature = "reassembly"))]
        let fate: Option<Fate> = None;
        if fate.is_some() {
            flags |= FRAGMENT;
        }
        if frame.declares() {
            flags |= DECLARES;
        }
        let mut sparse = Sparse {
            resync: frame.resync,
            ..Sparse::default()
        };
        let (class, gap) = sn_class(facts.sn_verdict);
        flags |= class << SN_SHIFT;
        sparse.sn_verdict = gap;
        #[cfg(feature = "reassembly")]
        {
            sparse.displaced = facts.displaced;
        }
        if sparse.has_any() {
            flags |= SPARSE;
        }
        let row = Self {
            anchor: frame.stream_offset as u64,
            locator,
            observed_at_ns: frame.observed_at_ns.unwrap_or(0),
            unit_len: narrow(frame.unit_len),
            wire_len: narrow(wire_len),
            unit_offset: narrow(frame.unit_offset),
            batch_index: narrow(frame.batch_index),
            context,
            prefix_width: u8::try_from(frame.prefix_width).unwrap_or(u8::MAX),
            kind: kind_of(frame),
            flags,
        };
        (row, sparse, fate)
    }

    fn direction(&self) -> Direction {
        if self.flags & SIDE_B != 0 {
            Direction::B
        } else {
            Direction::A
        }
    }

    fn observed_at_ns(&self) -> Option<u64> {
        (self.flags & TIMED != 0).then_some(self.observed_at_ns)
    }

    fn logged(&self) -> bool {
        self.flags & LOGGED != 0
    }

    /// The packet the row's unit came in, for one read out of a datagram.
    #[cfg(feature = "reassembly")]
    fn packet(&self) -> Option<u64> {
        self.logged().then_some(self.anchor)
    }

    /// Whether the index holds the unit's bytes, or what stays of them ([`KEPT`]).
    fn kept(&self) -> bool {
        self.flags & KEPT != 0
    }

    /// Whether the unit's bytes are a copy in the unit log.
    fn copied(&self) -> bool {
        self.logged() && !self.kept() && matches!(LogPlace::of(self.locator), LogPlace::Kept(_))
    }

    /// Whether the row leaves something behind when it goes: what it declared, or
    /// its place in a chain.
    fn leaves(&self) -> bool {
        self.flags & (DECLARES | FRAGMENT) != 0
    }

    /// The key of the row's unit in [`Index::kept`] and [`Index::skeletons`], for
    /// the row at `produced`: where the unit's first row is, or was.
    fn unit_key(&self, produced: u64) -> u64 {
        produced.saturating_sub(u64::from(self.batch_index))
    }

    /// Whether this row's unit is read from several stretches of the stream,
    /// which [`Index::spans`] keeps ([`LogPlace::Frames`]).
    fn in_frames(&self) -> bool {
        self.logged() && matches!(LogPlace::of(self.locator), LogPlace::Frames(_))
    }

    /// Where in its direction's stream the bytes this row's unit is read from
    /// begin, when they are the stream's: a streamed unit's body, or a logged
    /// unit whose place is the stream ([`LogPlace::Stream`]; a masked one needs
    /// the key that stands before it too, so it begins there). `None` for a unit
    /// the list's own log or the capture container holds, which no release of the
    /// stream can take from under it.
    fn stream_dependence(&self) -> Option<usize> {
        if self.kept() {
            return None;
        }
        if !self.logged() {
            return Some(self.body().0);
        }
        match LogPlace::of(self.locator) {
            LogPlace::Stream(at) => Some(at),
            LogPlace::StreamMasked(at) => Some(at.saturating_sub(MASK_KEY_LEN)),
            // The word is where the first stretch's bytes begin, which is the
            // first the unit needs (a later stretch stands after it).
            LogPlace::Frames(first) => Some(first),
            LogPlace::Kept(_) | LogPlace::Container(_) => None,
        }
    }

    /// The key of the row's unit in [`Index::wire_ends`]: its locator, which
    /// names one unit among the logged ones and one among each direction's
    /// streamed ones.
    fn end_key(&self) -> (u16, u64) {
        (self.flags & (LOGGED | SIDE_B), self.locator)
    }

    /// Where the body of a streamed unit begins and ends, in its direction's
    /// stream.
    fn body(&self) -> (usize, usize) {
        let from = self.locator as usize;
        (from, from.saturating_add(self.wire_len as usize))
    }

    /// Where the unit stands, in the space it was read in.
    fn anchor(&self) -> Anchor {
        if self.logged() {
            Anchor::packet(self.anchor as usize)
        } else {
            Anchor::bytes(self.anchor as usize)
        }
    }

    /// The row's head, which an entry answers without reading the unit.
    fn head(&self) -> RowHead {
        let anchor = self.anchor();
        RowHead {
            direction: self.direction(),
            stream_offset: anchor.offset,
            offset_space: anchor.space,
            batch_index: self.batch_index as usize,
            unit_offset: self.unit_offset as usize,
            unit_len: self.unit_len as usize,
            prefix_width: usize::from(self.prefix_width),
            // A datagram's anchor names a packet and has no end; the end of a
            // unit a layer below framed is the index's to say.
            wire_end: (!self.logged()).then(|| self.body().1),
            observed_at_ns: self.observed_at_ns(),
            kind: self.kind,
            decompressed: self.flags & DECOMPRESSED != 0,
            exceeds_negotiated_batch: self.flags & OVER_BATCH != 0,
            inadmissible_on_link: false,
            after_resync: self.flags & AFTER_RESYNC != 0,
        }
    }

    /// What the walk asks of this row when its unit is read again.
    #[cfg_attr(not(feature = "reassembly"), allow(unused_variables))]
    fn facts(&self, sparse: Option<&Sparse>, fate: Option<Fate>) -> MessageFacts {
        MessageFacts {
            unit_offset: self.unit_offset as usize,
            observed_at_ns: self.observed_at_ns(),
            sn_verdict: sn_verdict_of(
                (self.flags & SN_MASK) >> SN_SHIFT,
                sparse.and_then(|s| s.sn_verdict),
            ),
            #[cfg(feature = "reassembly")]
            fragment: fate,
            #[cfg(feature = "reassembly")]
            displaced: sparse.and_then(|s| s.displaced),
        }
    }
}

/// A message joined out of its pieces, as a reading asked for it
/// ([`Index::read_joined`]).
#[cfg(feature = "reassembly")]
struct ReadJoined {
    /// The bytes its records are read from.
    bytes: Vec<u8>,
    /// How many bytes of the whole message are a stand-in for what was let go.
    went: u64,
    /// For a message cut short inside its last payload, the bytes read as they
    /// were sent, and how many follow them.
    #[cfg(feature = "dissect")]
    cut: Option<(Vec<u8>, usize)>,
}

#[cfg(feature = "reassembly")]
impl ReadJoined {
    /// Whether the message is not, whole, what was sent.
    fn is_less(&self) -> bool {
        #[cfg(feature = "dissect")]
        let cut = self.cut.is_some();
        #[cfg(not(feature = "dissect"))]
        let cut = false;
        self.went > 0 || cut
    }
}

/// A row on its way out of a list.
struct Going<'a> {
    produced: u64,
    head: &'a RowHead,
    /// The message, or why it could not be read again; `None` for one that was not
    /// asked for, because it leaves nothing behind.
    read: Option<Result<&'a PassiveFrame, &'a ReadAgainRefused>>,
    /// Whether it carried a declaration.
    declares: bool,
}

impl<'a> Going<'a> {
    /// A row kept as its decoded frame.
    fn held(produced: u64, head: &'a RowHead, frame: &'a PassiveFrame) -> Self {
        Self {
            produced,
            head,
            read: Some(Ok(frame)),
            declares: frame.declares(),
        }
    }

    /// The message as read again, of a row that carried a declaration.
    fn declaration(&self) -> Option<Result<&'a PassiveFrame, &'a ReadAgainRefused>> {
        self.read.filter(|_| self.declares)
    }
}

/// What the rows of one unit leave behind when they go ([`UnitRow::leaves`]), as
/// the unit was read again for the first of them. The rows after it are handed
/// theirs from here, so letting go of a unit's rows one at a time reads it once.
#[derive(Debug)]
struct Leavings {
    /// [`UnitRow::unit_key`] of the unit's rows.
    unit: u64,
    /// The messages of those rows that have not gone, by produced-index, or why the
    /// unit could not be read again.
    rows: Result<VecDeque<(u64, PassiveFrame)>, ReadAgainRefused>,
    /// Heap bytes the frames of `rows` hold.
    heap: usize,
}

impl Leavings {
    /// Heap bytes of one frame.
    fn heap_of(frame: &PassiveFrame) -> usize {
        frame.body_heap().saturating_add(frame.declared_heap())
    }

    /// Take the message of the row at `produced`; those of the rows before it, which
    /// are gone, go with it.
    fn take(&mut self, produced: u64) -> Result<Option<PassiveFrame>, &ReadAgainRefused> {
        let rows = self.rows.as_mut().map_err(|refused| &*refused)?;
        while rows.front().is_some_and(|(row, _)| *row <= produced) {
            let Some((row, frame)) = rows.pop_front() else {
                break;
            };
            self.heap = self.heap.saturating_sub(Self::heap_of(&frame));
            if row == produced {
                return Ok(Some(frame));
            }
        }
        Ok(None)
    }

    /// Whether every one of them was taken.
    fn is_spent(&self) -> bool {
        self.rows.as_ref().is_ok_and(VecDeque::is_empty)
    }

    /// What it holds on the heap.
    fn allocated_bytes(&self) -> usize {
        let slots = self
            .rows
            .as_ref()
            .map_or(0, crate::heap_account::vec_deque_bytes);
        slots.saturating_add(self.heap)
    }
}

/// One framing unit an [`Index`] read again, and where its rows stand.
struct ReadAgain {
    /// The list position of the unit's first row still held.
    from: usize,
    /// That row's place in the unit: how many of the unit's rows a discard took.
    cut: usize,
    /// The unit's records not taken yet, in order: the record at the front is
    /// the unit's `next`-th.
    frames: VecDeque<PassiveFrame>,
    /// The place in the unit of the record at the front of `frames`.
    next: usize,
}

impl ReadAgain {
    /// Take the record that stands at list position `position`, if it is one
    /// of this unit's and not passed yet. The records before it are let go: a
    /// walk takes a unit's records in order, and a lookup takes one.
    fn take(&mut self, position: usize) -> Option<PassiveFrame> {
        let k = position.checked_sub(self.from)?.checked_add(self.cut)?;
        // A record already passed is not handed out again.
        let skip = k.checked_sub(self.next)?;
        self.frames.drain(..skip.min(self.frames.len()));
        self.next = k.saturating_add(1);
        self.frames.pop_front()
    }
}

impl Index {
    /// Append a row kept whole; `produced` is its produced-index.
    fn push_held(&mut self, produced: u64, frame: PassiveFrame) {
        self.entries.push_held();
        self.hold(produced, frame);
    }

    /// Keep the frame of the row at `produced`.
    fn hold(&mut self, produced: u64, frame: PassiveFrame) {
        self.declared_bytes = self.declared_bytes.saturating_add(frame.declared_heap());
        self.held.insert(produced, frame);
    }

    /// See [`MessageList::rest_bytes`].
    fn rest_bytes(&self) -> usize {
        let units = bytes_of([
            self.skeleton_bytes,
            self.declared_bytes,
            self.leavings.as_ref().map_or(0, Leavings::allocated_bytes),
        ]);
        #[cfg(feature = "reassembly")]
        let units = units.saturating_add(self.joins.skeleton_bytes);
        units
    }

    /// Append the rows of one unit, lying where `locus` says, as entries;
    /// `produced` is the produced-index of the first of them. `spans` are the
    /// stretches of a unit joined out of several ([`LogPlace::Frames`]), kept once.
    /// `pieces` are the chains the unit's fragments complete
    /// ([`MessageList::pieces_completed`]), and `packet` the packet the unit came
    /// in.
    // Seven: the unit as its two doors hand it, and what the list knows of it.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(feature = "reassembly"), allow(unused_variables, unused_mut))]
    fn push_unit(
        &mut self,
        produced: u64,
        start: FlowContext,
        frames: &[PassiveFrame],
        locus: Locus,
        mut spans: Option<Vec<StreamSpan>>,
        mut pieces: Vec<Completed>,
        packet: u64,
    ) {
        if self.contexts.last() != Some(&start) {
            self.contexts.push(start);
        }
        #[cfg(feature = "reassembly")]
        let first_produced = produced.saturating_sub(self.entries.len() as u64);
        // The context just pushed, or the last one, which is `start`.
        let context = u32::try_from(self.contexts.len().saturating_sub(1)).unwrap_or(u32::MAX);
        for (k, frame) in frames.iter().enumerate() {
            let (row, sparse, fate) = UnitRow::of(frame, locus, context);
            let row_produced = produced.saturating_add(k as u64);
            if row.flags & SPARSE != 0 {
                self.sparse.insert(row_produced, sparse);
            }
            #[cfg(feature = "reassembly")]
            if let Some(fate) = fate {
                self.fates.insert(row_produced, FateClass::of(&fate));
                if let FragmentFate::Joined(joined) = fate {
                    let pieces = pieces
                        .iter()
                        .position(|completed| completed.row == row_produced)
                        .map(|at| pieces.swap_remove(at))
                        // The unit's own rows are not appended yet, and are whole.
                        .filter(|completed| {
                            completed.pieces.iter().all(|&piece| {
                                piece >= produced || self.reads(piece, first_produced)
                            })
                        });
                    self.join(row_produced, joined, pieces, packet);
                }
            }
            #[cfg(not(feature = "reassembly"))]
            let _ = fate;
            if let (
                0,
                Locus::Logged {
                    wire_end: Some(end),
                    ..
                },
            ) = (k, locus)
            {
                self.wire_ends.insert(row.end_key(), end as u64);
            }
            if k == 0 {
                if let Some(spans) = spans.take() {
                    self.spans.insert(row.end_key(), spans);
                }
                if row.copied() {
                    self.bodies = self.bodies.saturating_add(row.wire_len as usize);
                }
            }
            self.entries.push_back(row);
        }
    }

    /// Keep how the message `row` completed is read: from `pieces` when the list
    /// knows them, and as the copy `joined` otherwise.
    #[cfg(feature = "reassembly")]
    fn join(&mut self, row: u64, joined: Vec<u8>, pieces: Option<Completed>, packet: u64) {
        if let Some(mut completed) = pieces {
            completed.pieces.shrink_to_fit();
            self.joins.completes.insert(completed.chain_id, row);
            self.joins.pieces.insert(row, completed);
        } else {
            self.joins_own(row, joined, packet);
        }
    }

    /// Hold `joined`, the message `row` completed, as a copy.
    #[cfg(feature = "reassembly")]
    fn joins_own(&mut self, row: u64, joined: Vec<u8>, packet: u64) {
        self.bodies = self.bodies.saturating_add(joined.len());
        let bytes = joined.into_boxed_slice();
        self.joins.own.insert(row, Kept { bytes, packet });
    }

    /// Whether the piece the row at `produced` carries can be read again: the row
    /// is an entry, and nothing of its unit was let go of.
    #[cfg(feature = "reassembly")]
    fn reads(&self, produced: u64, first_produced: u64) -> bool {
        match self.entry_at(produced, first_produced) {
            Some(Entry::Unit(row)) => {
                !row.kept()
                    || self
                        .skeletons
                        .get(&row.unit_key(produced))
                        .is_none_or(|skeleton| !skeleton.has_holes())
            }
            Some(Entry::Held) | None => false,
        }
    }

    /// What the row at produced-index `produced` is, if it is held.
    fn entry_at(&self, produced: u64, first_produced: u64) -> Option<Entry> {
        let position = produced.checked_sub(first_produced)?;
        self.entry(usize::try_from(position).ok()?)
    }

    /// The message the row at `row` completed, joined, or its first bytes as far
    /// as `reading` reaches; and how many bytes of the whole message are a
    /// stand-in for what was let go.
    #[cfg(feature = "reassembly")]
    fn joined(
        &self,
        row: u64,
        first_produced: u64,
        source: &dyn UnitBytes,
        reading: Reading,
    ) -> Result<(Vec<u8>, u64), ReadAgainRefused> {
        let (first, head) = match reading {
            Reading::Whole | Reading::Declarations => (usize::MAX, 0),
            #[cfg(feature = "dissect")]
            Reading::Front(reach) => (reach.first(), reach.head),
        };
        if let Some(own) = self.joins.own.get(&row) {
            return Ok((up_to(first, &own.bytes).to_vec(), 0));
        }
        if let Some(skeleton) = self.joins.skeletons.get(&row) {
            let bytes = skeleton.filled(source.filler(), first);
            return Ok((bytes, skeleton.let_go()));
        }
        let pieces = self
            .joins
            .pieces
            .get(&row)
            .ok_or(ReadAgainRefused::PieceGone)?;
        let mut joined = Vec::with_capacity(pieces.whole.min(first));
        // The unit last opened, by its key: the pieces of a small message can be
        // one batch's.
        let mut opened: Option<(u64, Vec<u8>)> = None;
        for &piece in &pieces.pieces {
            let left = first.saturating_sub(joined.len());
            if left == 0 {
                break;
            }
            let Some(Entry::Unit(at)) = self.entry_at(piece, first_produced) else {
                return Err(ReadAgainRefused::PieceGone);
            };
            if at.flags & DECOMPRESSED == 0 {
                self.join_piece(&at, piece, source, (left, head), &mut joined)?;
                continue;
            }
            let key = at.unit_key(piece);
            if opened.as_ref().is_none_or(|(held, _)| *held != key) {
                let (unit, plain) = self.unit_bytes(&at, piece, source, usize::MAX)?;
                let unit = match plain {
                    Some(_) => Some(unit.into_owned()),
                    None => open_unit(&unit),
                };
                opened = unit.map(|unit| (key, unit));
            }
            let bytes = opened
                .as_ref()
                .and_then(|(_, unit)| piece_at(unit, at.unit_offset as usize))
                .ok_or(ReadAgainRefused::PieceGone)?;
            joined.extend_from_slice(up_to(left, bytes));
        }
        Ok((joined, 0))
    }

    /// Append to `joined` the first `left` bytes of the piece that `at`, the row
    /// at `piece`, carries, all of it when it is no longer. No more of its unit
    /// is read than they and `head` bytes in front of them take, unless the piece
    /// begins further on.
    #[cfg(feature = "reassembly")]
    fn join_piece(
        &self,
        at: &UnitRow,
        piece: u64,
        source: &dyn UnitBytes,
        (left, head): (usize, usize),
        joined: &mut Vec<u8>,
    ) -> Result<(), ReadAgainRefused> {
        let from = at.unit_offset as usize;
        let near = from.saturating_add(head).saturating_add(left);
        for first in [near, usize::MAX] {
            let (unit, _) = self.unit_bytes(at, piece, source, first)?;
            let whole = unit.len() >= at.wire_len as usize;
            if let Some(bytes) = piece_at(&unit, from) {
                if whole || bytes.len() >= left {
                    joined.extend_from_slice(up_to(left, bytes));
                    return Ok(());
                }
            }
            if whole {
                break;
            }
        }
        Err(ReadAgainRefused::PieceGone)
    }

    /// The message the row at `row` completed, as `reading` asks for it.
    #[cfg(feature = "reassembly")]
    fn read_joined(
        &self,
        row: u64,
        first_produced: u64,
        source: &dyn UnitBytes,
        reading: Reading,
    ) -> Result<ReadJoined, ReadAgainRefused> {
        #[cfg(feature = "dissect")]
        if let Reading::Front(reach) = reading {
            let whole = self.joins.len_of(row);
            if let Some(whole) = whole.filter(|whole| *whole > reach.first()) {
                let (front, went) = self.joined(row, first_produced, source, reading)?;
                let front = Cow::Owned(front);
                if let Some(short) = Short::of(front, 0, whole, reach.keep, Stands::Records) {
                    return Ok(ReadJoined {
                        bytes: short.as_a_whole().into_owned(),
                        went,
                        cut: Some((short.sent.into_owned(), short.unread)),
                    });
                }
            }
        }
        #[cfg(not(feature = "dissect"))]
        let _ = reading;
        let (bytes, went) = self.joined(row, first_produced, source, Reading::Whole)?;
        Ok(ReadJoined {
            bytes,
            went,
            #[cfg(feature = "dissect")]
            cut: None,
        })
    }

    /// The unit of `row`, the row at `produced`, cut short inside the payload its
    /// last record ends in, where `reach` says; `None` for a unit to read whole.
    /// `last` is where that record stands in the unit, and
    /// its kind; `start` the context the unit was read in.
    #[cfg(feature = "dissect")]
    fn short_unit<'a>(
        &'a self,
        row: &UnitRow,
        produced: u64,
        source: &'a dyn UnitBytes,
        reach: Reach,
        start: &FlowContext,
        last: (usize, u8),
    ) -> Option<Short<'a>> {
        let whole = row.wire_len as usize;
        // An lz4 batch opens whole or not at all.
        if whole <= reach.first() || row.flags & DECOMPRESSED != 0 {
            return None;
        }
        let (at, kind) = last;
        let stands = match FrameKind::of_code(kind) {
            Some(FrameKind::Frame | FrameKind::Fragment) => Stands::Transport,
            Some(FrameKind::Network) => Stands::Network,
            _ => return None,
        };
        let first = reach.first();
        let (front, _) = self.unit_bytes(row, produced, source, first).ok()?;
        // With no Init in the capture, a unit that can open with a batch header is
        // read both ways to tell which it has, and only a whole one can be.
        let could_be_headed = front
            .first()
            .is_some_and(|byte| byte & !BATCH_HEADER_COMPRESSION == 0);
        if start.holds_no_init() && could_be_headed {
            return None;
        }
        Short::of(front, at, whole, reach.keep, stands)
    }

    /// Stop reading the message `row` completed from its pieces, one of which is
    /// about to go: hold a copy of it, or, when the piece's body is what goes
    /// (`let_go`), what stays of it without its bodies.
    #[cfg(feature = "reassembly")]
    fn detach(&mut self, row: u64, first_produced: u64, let_go: bool, source: &dyn UnitBytes) {
        let reads_pieces = self.joins.pieces.contains_key(&row);
        if !reads_pieces && !(let_go && self.joins.own.contains_key(&row)) {
            return;
        }
        let joined = self.joined(row, first_produced, source, Reading::Whole);
        self.bodies = self.bodies.saturating_sub(self.joins.forget(row));
        // A message that no longer joins is refused as it is read.
        let Ok((joined, _)) = joined else {
            return;
        };
        if let_go {
            let mut bodies = Vec::new();
            bodies_of_batch(&joined, 0, &mut bodies);
            let cut = Skeleton::cut(&joined, bodies, None);
            let joins = &mut self.joins;
            joins.skeleton_bytes = joins.skeleton_bytes.saturating_add(cut.allocated_bytes());
            joins.skeletons.insert(row, cut);
        } else {
            let packet = match self.entry_at(row, first_produced) {
                Some(Entry::Unit(at)) => at.packet(),
                _ => None,
            };
            // A streamed row's packet is not kept: its message goes with the
            // oldest, as its first piece just did.
            self.joins_own(row, joined, packet.unwrap_or(0));
        }
    }

    /// The oldest body the index holds and the packet it came in: see
    /// [`MessageList::oldest_body`].
    fn oldest_body(&mut self, first_produced: u64) -> Option<(u64, OldestBody)> {
        let logged = self.oldest_logged(first_produced);
        let kept = self
            .kept
            .iter()
            .next()
            .map(|(unit, kept)| (kept.packet, OldestBody::Unit(*unit)));
        #[cfg(feature = "reassembly")]
        let joined = self
            .joins
            .own
            .iter()
            .next()
            .map(|(row, own)| (own.packet, OldestBody::Joined(*row)));
        #[cfg(not(feature = "reassembly"))]
        let joined = None;
        [logged, kept, joined]
            .into_iter()
            .flatten()
            .min_by_key(|(packet, _)| *packet)
    }

    /// The oldest unit whose bytes are a copy in the unit log.
    fn oldest_logged(&mut self, first_produced: u64) -> Option<(u64, OldestBody)> {
        if self.log.allocated() == 0 {
            return None;
        }
        self.logged_from = self.logged_from.max(first_produced);
        while let Some(entry) = self.entry_at(self.logged_from, first_produced) {
            #[cfg(test)]
            {
                self.walked += 1;
            }
            if let Entry::Unit(row) = entry {
                if row.copied() {
                    let unit = row.unit_key(self.logged_from);
                    return Some((row.anchor, OldestBody::Unit(unit)));
                }
            }
            self.logged_from = self.logged_from.saturating_add(1);
        }
        None
    }

    /// Let go of `oldest`, which [`Self::oldest_body`] named: see
    /// [`MessageList::let_go_oldest_body`]. The messages read from the unit's
    /// fragments were detached from it.
    fn let_go(
        &mut self,
        first_produced: u64,
        oldest: OldestBody,
        source: &dyn UnitBytes,
    ) -> LetGoBodies {
        match oldest {
            OldestBody::Whole(_) => LetGoBodies::default(),
            OldestBody::Unit(unit) => self.let_go_unit(first_produced, unit, source),
            #[cfg(feature = "reassembly")]
            OldestBody::Joined(row) => {
                self.detach(row, first_produced, true, source);
                LetGoBodies::default()
            }
        }
    }

    /// Let go of the bodies of the unit at `unit` ([`UnitRow::unit_key`]), whose
    /// bytes the index holds, and keep the rest of it.
    fn let_go_unit(
        &mut self,
        first_produced: u64,
        unit: u64,
        source: &dyn UnitBytes,
    ) -> LetGoBodies {
        // A discard can have taken the first of the unit's rows.
        let from = unit.max(first_produced);
        let Some(Entry::Unit(row)) = self.entry_at(from, first_produced) else {
            // No row reads it.
            self.release_unit_bytes(None, unit);
            return LetGoBodies::default();
        };
        let position = usize::try_from(from.saturating_sub(first_produced)).unwrap_or(usize::MAX);
        let read = self.read_unit(row, position, first_produced, source, Reading::Whole);
        let skeleton = read
            .as_ref()
            .ok()
            .and_then(|read| self.cut_unit(&row, from, read, source));
        self.release_unit_bytes(Some(&row), unit);
        let rows = position..self.unit_end(position);
        for at in rows.clone() {
            self.entries.keep(at);
        }
        let Ok(mut read) = read else {
            // The unit never read again: its rows are refused, as they were.
            return LetGoBodies::one(u64::from(row.wire_len));
        };
        if let Some(skeleton) = skeleton {
            self.skeleton_bytes = self
                .skeleton_bytes
                .saturating_add(skeleton.allocated_bytes());
            self.skeletons.insert(unit, skeleton);
            let again = self
                .entry(position)
                .and_then(|entry| match entry {
                    Entry::Unit(row) => self
                        .read_unit(row, position, first_produced, source, Reading::Whole)
                        .ok(),
                    Entry::Held => None,
                })
                .filter(|again| {
                    again.frames.len() == read.frames.len()
                        && again
                            .frames
                            .iter()
                            .zip(&read.frames)
                            .all(|(again, first)| again.reads_alike(first))
                });
            if let Some(again) = again {
                return again.frames.iter().skip(again.cut).fold(
                    LetGoBodies::default(),
                    |mut went, frame| {
                        // Not the frame's own [`Body`]: a joined message's bytes
                        // are its pieces'.
                        let start = frame.unit_offset;
                        let end = again
                            .frames
                            .get(frame.batch_index.saturating_add(1))
                            .map_or(usize::MAX, |next| next.unit_offset);
                        went.absorb(LetGoBodies::one(
                            self.skeletons
                                .get(&unit)
                                .map_or(0, |skeleton| skeleton.let_go_in(start..end)),
                        ));
                        went
                    },
                );
            }
            self.release_unit_bytes(None, unit);
        }
        // What is left without its bodies does not read as it did (a message no
        // walk names, bytes a codec refused for what they said): the rows stay as
        // the frames they read as, less what they carried.
        let mut went = LetGoBodies::default();
        for at in rows {
            let Some(mut frame) = read.take(at) else {
                break;
            };
            let key = first_produced.saturating_add(at as u64);
            went.absorb(LetGoBodies::one(frame.let_go_of_body()));
            self.entries.hold(at);
            self.sparse.remove(&key);
            #[cfg(feature = "reassembly")]
            {
                self.fates.remove(&key);
                self.bodies = self.bodies.saturating_sub(self.joins.forget(key));
            }
            self.hold(key, frame);
        }
        if row.flags & WIRE_END != 0 {
            self.wire_ends.remove(&row.end_key());
        }
        went
    }

    /// The unit of `row` without the bodies of its messages, which `read` holds
    /// decoded; `None` when its bytes are not held or do not open. A unit with no
    /// body in it is kept as it crossed the wire.
    fn cut_unit(
        &self,
        row: &UnitRow,
        produced: u64,
        read: &ReadAgain,
        source: &dyn UnitBytes,
    ) -> Option<Skeleton> {
        let (wire, _) = self.unit_bytes(row, produced, source, usize::MAX).ok()?;
        let opened = (row.flags & DECOMPRESSED != 0).then_some(wire.len());
        let plain = match opened {
            Some(_) => Cow::Owned(open_unit(&wire)?),
            None => Cow::Borrowed(&*wire),
        };
        let mut bodies = Vec::new();
        for frame in &read.frames {
            let at = frame.unit_offset;
            match &frame.frame {
                Err(_) | Ok(InboundFrame::Unknown { .. }) => {
                    remainder(at..plain.len(), &mut bodies);
                }
                Ok(InboundFrame::Network { .. }) => {
                    bodies_of_message(&plain, at, true, &mut bodies);
                }
                Ok(_) => bodies_of_message(&plain, at, false, &mut bodies),
            }
        }
        let skeleton = Skeleton::cut(&plain, bodies, opened);
        Some(if skeleton.has_holes() {
            skeleton
        } else {
            Skeleton::cut(&wire, Vec::new(), None)
        })
    }

    /// Stop holding the bytes of the unit at `unit`, `row` one of its rows, whatever holds
    /// them: a copy, what stays of the unit without its bodies, or the unit log.
    fn release_unit_bytes(&mut self, row: Option<&UnitRow>, unit: u64) {
        let cut = self.skeletons.remove(&unit);
        if let Some(cut) = &cut {
            self.skeleton_bytes = self.skeleton_bytes.saturating_sub(cut.allocated_bytes());
        }
        let went = match (self.kept.remove(&unit), cut) {
            (Some(kept), _) => kept.bytes.len(),
            // A unit cut of its bodies has none: they were counted as they went.
            (None, Some(_)) => 0,
            (None, None) => match row {
                Some(row) if row.copied() => {
                    self.log
                        .release_through(LogPlace::of(row.locator), row.wire_len as usize);
                    row.wire_len as usize
                }
                _ => 0,
            },
        };
        self.bodies = self.bodies.saturating_sub(went);
    }

    /// The position past the last row of the unit the entry at `position` is in.
    fn unit_end(&self, position: usize) -> usize {
        let mut end = position;
        let mut next = None;
        while let Some(Entry::Unit(row)) = self.entry(end) {
            if next.is_some_and(|next| next != row.batch_index) {
                break;
            }
            next = row.batch_index.checked_add(1);
            end = end.saturating_add(1);
        }
        end
    }

    /// What the row at `position` is.
    #[inline]
    fn entry(&self, position: usize) -> Option<Entry> {
        self.entries.get(position).map(|row| row.entry())
    }

    /// The frame of the row kept whole at `position`.
    #[inline]
    fn held(&self, position: usize, first_produced: u64) -> Option<&PassiveFrame> {
        self.held
            .get(&first_produced.saturating_add(position as u64))
    }

    /// See [`MessageList::oldest_streamed_unit`].
    fn oldest_streamed_unit(
        &mut self,
        first_produced: u64,
        direction: Direction,
    ) -> Option<StreamedUnit> {
        let seat = usize::from(direction == Direction::B);
        let mut at = self
            .kept_below
            .get(seat)
            .copied()
            .unwrap_or(0)
            .max(first_produced);
        let mut found = None;
        while let Some(entry) = self.entry_at(at, first_produced) {
            #[cfg(test)]
            {
                self.walked += 1;
            }
            if let Entry::Unit(row) = entry {
                if row.direction() == direction && row.stream_dependence().is_some() {
                    found = Some(StreamedUnit {
                        anchor: usize::try_from(row.anchor).unwrap_or(usize::MAX),
                        end: self.source_end(&row),
                    });
                    break;
                }
            }
            at = at.saturating_add(1);
        }
        if let Some(below) = self.kept_below.get_mut(seat) {
            *below = at;
        }
        found
    }

    /// Past the last byte of its holder's stream the unit of `row` is read from.
    fn source_end(&self, row: &UnitRow) -> usize {
        if !row.logged() {
            return row.body().1;
        }
        let len = row.wire_len as usize;
        match LogPlace::of(row.locator) {
            LogPlace::Stream(at) | LogPlace::StreamMasked(at) => at.saturating_add(len),
            LogPlace::Frames(first) => self
                .spans
                .get(&row.end_key())
                .and_then(|spans| spans.iter().last())
                .map_or(first, |span| span.at.saturating_add(span.len as usize)),
            LogPlace::Kept(_) | LogPlace::Container(_) => 0,
        }
    }

    /// Take over the bytes of every unit of `direction` that begins before
    /// stream offset `offset`: see [`MessageList::keep_before`].
    ///
    /// A direction's rows are in stream order (its units are read in the order
    /// their bytes arrive, and a unit's rows sit together), so the walk stops at
    /// the first row of the direction whose bytes begin at or past `offset`.
    fn keep_before(
        &mut self,
        first_produced: u64,
        direction: Direction,
        offset: usize,
        source: &dyn UnitBytes,
    ) -> Result<(), ReadAgainRefused> {
        let seat = usize::from(direction == Direction::B);
        let below = self.kept_below.get(seat).copied().unwrap_or(0);
        let mut position =
            usize::try_from(below.saturating_sub(first_produced)).unwrap_or(usize::MAX);
        // Positions below the entries' count, so stepping on does not wrap.
        while let Some(entry) = self.entry(position) {
            #[cfg(test)]
            {
                self.walked += 1;
            }
            let read_at = match entry {
                Entry::Unit(row) if row.direction() == direction => {
                    row.stream_dependence().map(|at| (row, at))
                }
                // A unit the list or the capture container holds is read from no
                // stream, and no stream releases it.
                _ => None,
            };
            let Some((row, at)) = read_at else {
                position = position.saturating_add(1);
                continue;
            };
            if at >= offset {
                break;
            }
            let produced = first_produced.saturating_add(position as u64);
            let (bytes, _) = self.unit_bytes(&row, produced, source, usize::MAX)?;
            let bytes = bytes.into_owned();
            // The row's anchor and not where the unit is read: a plaintext's
            // offsets are no stream's, and its row stands at its record.
            let packet = usize::try_from(row.anchor)
                .ok()
                .and_then(|anchor| source.packet_of(direction, anchor))
                .unwrap_or(0);
            self.bodies = self.bodies.saturating_add(bytes.len());
            self.kept.insert(
                row.unit_key(produced),
                Kept {
                    bytes: bytes.into_boxed_slice(),
                    packet,
                },
            );
            let end = self.unit_end(position);
            for at in position..end {
                self.entries.keep(at);
            }
            position = end;
            // The stretches the unit was joined out of were read for it.
            if row.in_frames() {
                self.spans.remove(&row.end_key());
            }
        }
        if let Some(below) = self.kept_below.get_mut(seat) {
            *below = first_produced.saturating_add(position.min(self.entries.len()) as u64);
        }
        Ok(())
    }

    /// [`MessageList::restate_from`] over the rows from `from` on.
    fn restate_from(
        &mut self,
        first_produced: u64,
        from: usize,
        restate: &mut dyn FnMut(Direction, usize, Option<usize>) -> (usize, Option<usize>),
    ) {
        for position in from..self.entries.len() {
            match self.entry(position) {
                Some(Entry::Held) => {
                    let key = first_produced.saturating_add(position as u64);
                    if let Some(frame) = self.held.get_mut(&key) {
                        let (offset, end) =
                            restate(frame.direction, frame.stream_offset, frame.wire_end);
                        frame.stream_offset = offset;
                        frame.wire_end = end;
                    }
                }
                Some(Entry::Unit(row)) => {
                    let head = self.unit_head(&row);
                    let (offset, end) = restate(head.direction, head.stream_offset, head.wire_end);
                    let key = row.end_key();
                    match end {
                        Some(end) => self.wire_ends.insert(key, end as u64),
                        None => self.wire_ends.remove(&key),
                    };
                    if let Some(mut slot) = self.entries.get(position) {
                        slot.anchor = offset as u64;
                        slot.flags |= WIRE_END;
                        self.entries.set(position, slot);
                    }
                }
                None => break,
            }
        }
    }

    /// Read again the unit of `row`, the entry at `position`; `first_produced`
    /// is the produced-index of the oldest row held.
    ///
    /// Refused when neither the list's log nor `source` holds the unit's bytes,
    /// or the unit does not read again into the records its entries describe.
    /// Either says the list and its source have come apart: a holder releases
    /// bytes only behind the oldest row it still holds, a reader of a list whose
    /// units are in a lent container hands the container in, and the walk that
    /// read the unit is the walk that reads it again. A row read on would not be
    /// the one the capture holds, so none is.
    fn read_unit(
        &self,
        row: UnitRow,
        position: usize,
        first_produced: u64,
        source: &dyn UnitBytes,
        reading: Reading,
    ) -> Result<ReadAgain, ReadAgainRefused> {
        let batch = row.batch_index as usize;
        // Rows of a unit sit together, so the unit's rows begin `batch` rows
        // before this one, unless a discard took the first of them, which
        // leaves this unit at the front of the list.
        let (from, cut) = match position.checked_sub(batch) {
            Some(from) => (from, 0),
            None => (0, self.cut.len()),
        };
        let mut messages: Vec<MessageFacts> = self.cut.get(..cut).unwrap_or_default().to_vec();
        let mut resync = if cut > 0 { self.cut_resync } else { None };
        // The rows whose joined message is not what was sent, by their place in the
        // unit.
        #[cfg(feature = "reassembly")]
        let mut joined_less: Vec<(usize, ReadJoined)> = Vec::new();
        #[cfg(feature = "dissect")]
        let mut last_kind = 0;
        for (at, entry) in self.entries.iter_from(from).enumerate() {
            let Entry::Unit(member) = entry.entry() else {
                break;
            };
            if member.batch_index as usize != messages.len() {
                break;
            }
            #[cfg(feature = "dissect")]
            {
                last_kind = member.kind;
            }
            let member_produced = first_produced.saturating_add(from.saturating_add(at) as u64);
            let sparse = (member.flags & SPARSE != 0)
                .then(|| self.sparse.get(&member_produced))
                .flatten();
            if messages.is_empty() {
                resync = sparse.and_then(|s| s.resync);
            }
            #[cfg(feature = "reassembly")]
            let fate = match (member.flags & FRAGMENT != 0)
                .then(|| self.fates.get(&member_produced))
                .flatten()
            {
                Some(FateClass::Joined)
                    if reading == Reading::Declarations && member.flags & DECLARES == 0 =>
                {
                    Some(FragmentFate::Joined(Vec::new()))
                }
                Some(FateClass::Joined) => {
                    let mut read =
                        self.read_joined(member_produced, first_produced, source, reading)?;
                    let bytes = core::mem::take(&mut read.bytes);
                    if read.is_less() {
                        joined_less.push((messages.len(), read));
                    }
                    Some(FragmentFate::Joined(bytes))
                }
                Some(&fate) => Some(fate.with(Vec::new())),
                None => None,
            };
            #[cfg(not(feature = "reassembly"))]
            let fate: Option<Fate> = None;
            messages.push(member.facts(sparse, fate));
        }
        let start = *self
            .contexts
            .get(row.context as usize)
            .ok_or(ReadAgainRefused::NoContext)?;
        let facts = UnitFacts {
            start,
            resync,
            unit_instant: messages.first().and_then(|m| m.observed_at_ns),
            messages,
        };
        let direction = row.direction();
        let produced = first_produced.saturating_add(position as u64);
        #[cfg(feature = "dissect")]
        let short = match (reading, facts.messages.last()) {
            (Reading::Front(reach), Some(last)) => self.short_unit(
                &row,
                produced,
                source,
                reach,
                &start,
                (last.unit_offset, last_kind),
            ),
            _ => None,
        };
        #[cfg(feature = "dissect")]
        let as_read = short
            .as_ref()
            .map(|short| (short.as_a_whole(), short.unread));
        #[cfg(not(feature = "dissect"))]
        let as_read: Option<(Cow<'_, [u8]>, usize)> = {
            let _ = reading;
            None
        };
        let (bytes, opened, unread) = match as_read {
            Some((bytes, unread)) => (bytes, None, unread),
            None => {
                let (bytes, opened) = self.unit_bytes(&row, produced, source, usize::MAX)?;
                (bytes, opened, 0)
            }
        };
        let mut frames = redecode_unit_with(
            UnitInput {
                direction,
                bytes: &bytes,
                anchor: row.anchor(),
                prefix_width: usize::from(row.prefix_width),
                // A byte stream is a unicast link by construction; a datagram's
                // link said which it was when the unit was logged.
                handshake: if row.flags & NO_HANDSHAKE != 0 {
                    LinkHandshake::Absent
                } else {
                    LinkHandshake::Present
                },
                opened,
            },
            facts,
            unread,
        )
        .map_err(ReadAgainRefused::ReadDifferently)?;
        #[cfg(feature = "dissect")]
        if let (Some(short), Some(last)) = (&short, frames.last_mut()) {
            last.of_a_longer_message(&short.sent, short.unread);
        }
        // The end a layer below gave the unit is no fact of its bytes.
        if let Some(end) = self.stated_end(&row) {
            for frame in &mut frames {
                frame.wire_end = end;
            }
        }
        if let Some(skeleton) = self.skeleton_of(&row, produced) {
            let mut end = usize::MAX;
            for frame in frames.iter_mut().rev() {
                frame.body = Body::less(skeleton.let_go_in(frame.unit_offset..end));
                end = frame.unit_offset;
            }
        }
        // A message joined out of pieces is what its row carries, wherever the
        // bytes of its last piece are.
        #[cfg(feature = "reassembly")]
        for (at, read) in joined_less {
            if let Some(frame) = frames.get_mut(at) {
                if read.went > 0 {
                    frame.body = Body::less(read.went);
                }
                #[cfg(feature = "dissect")]
                if let Some((sent, unread)) = read.cut {
                    frame.of_a_longer_join(sent, unread);
                }
            }
        }
        Ok(ReadAgain {
            from,
            cut,
            frames: VecDeque::from(frames),
            next: 0,
        })
    }

    /// The bytes the unit of `row`, the row at `produced`, is read from: its own,
    /// or, once its bodies were let go, those with a stand-in for each; and, when
    /// they are an lz4 batch opened, the length it had on the wire
    /// ([`UnitInput::opened`]). The first `first` of them, all when they are no
    /// more. Refused where [`Self::read_unit`] says.
    fn unit_bytes<'a>(
        &'a self,
        row: &UnitRow,
        produced: u64,
        source: &'a dyn UnitBytes,
        first: usize,
    ) -> Result<(Cow<'a, [u8]>, Option<usize>), ReadAgainRefused> {
        if let Some(skeleton) = self.skeleton_of(row, produced) {
            let bytes = skeleton.filled(source.filler(), first);
            return Ok((Cow::Owned(bytes), skeleton.opened()));
        }
        match self.held_unit_bytes(row, produced, source, first) {
            Some(bytes) => Ok((bytes, None)),
            None if row.logged() || row.kept() => Err(ReadAgainRefused::LogGone {
                len: row.wire_len as usize,
            }),
            None => {
                let (from, to) = row.body();
                Err(ReadAgainRefused::StreamGone {
                    direction: row.direction(),
                    from,
                    to,
                })
            }
        }
    }

    /// What stays of the unit of `row`, the row at `produced`, once its bodies
    /// were let go.
    fn skeleton_of(&self, row: &UnitRow, produced: u64) -> Option<&Skeleton> {
        row.kept()
            .then(|| self.skeletons.get(&row.unit_key(produced)))
            .flatten()
    }

    /// The first `first` bytes of the unit of `row`, the row at `produced`, as they
    /// crossed the wire, all of them when they are no more; `None` when neither
    /// the list nor `source` holds them.
    fn held_unit_bytes<'a>(
        &'a self,
        row: &UnitRow,
        produced: u64,
        source: &'a dyn UnitBytes,
        first: usize,
    ) -> Option<Cow<'a, [u8]>> {
        if row.kept() {
            let unit = row.unit_key(produced);
            return match self.kept.get(&unit) {
                Some(kept) => Some(Cow::Borrowed(up_to(first, &kept.bytes))),
                None => self
                    .skeletons
                    .get(&unit)
                    .filter(|skeleton| !skeleton.has_holes())
                    .map(|skeleton| Cow::Owned(skeleton.filled(0, first))),
            };
        }
        let whole = row.wire_len as usize;
        let len = whole.min(first);
        if !row.logged() {
            let (body, _) = row.body();
            return source.stream_bytes(row.direction(), body, body.saturating_add(len));
        }
        match LogPlace::of(row.locator) {
            // The unit is the stream's own bytes: the holder's source reads it.
            LogPlace::Stream(at) => {
                source.stream_bytes(row.direction(), at, at.saturating_add(len))
            }
            // The unit is the stream's bytes under a mask whose key stands just
            // before them: read both and unmask, a copy that lives for this read.
            LogPlace::StreamMasked(at) => StreamSpan {
                at,
                len: u32::try_from(len).unwrap_or(row.wire_len),
                masked: true,
            }
            .read(row.direction(), source),
            // The unit is several stretches of the stream, joined in order: a
            // copy that lives for this read too.
            LogPlace::Frames(_) => {
                let mut joined = Vec::with_capacity(len);
                for span in self.spans.get(&row.end_key())? {
                    let left = len.saturating_sub(joined.len());
                    if left == 0 {
                        break;
                    }
                    let span = StreamSpan {
                        len: u32::try_from(left).map_or(span.len, |left| span.len.min(left)),
                        ..*span
                    };
                    joined.extend_from_slice(&span.read(row.direction(), source)?);
                }
                (joined.len() == len).then_some(Cow::Owned(joined))
            }
            place => self
                .log
                .get(place, whole, source.container())
                .map(|unit| Cow::Borrowed(up_to(len, unit))),
        }
    }

    /// The row at `position` as a reader is handed it: `None` past the end,
    /// refused where [`Self::read_unit`] says.
    fn row<'a>(
        &'a self,
        position: usize,
        first_produced: u64,
        source: &dyn UnitBytes,
        reading: Reading,
    ) -> Result<Option<Row<'a>>, ReadAgainRefused> {
        let produced = first_produced.saturating_add(position as u64);
        let Some(entry) = self.entry(position) else {
            return Ok(None);
        };
        Ok(match entry {
            Entry::Held => self
                .held(position, first_produced)
                .map(|frame| Row::held(frame, produced)),
            Entry::Unit(row) => self
                .read_unit(row, position, first_produced, source, reading)?
                .take(position)
                .map(|frame| Row::read(frame, produced)),
        })
    }

    /// The end on the wire the index states for `row` ([`WIRE_END`]): `None`
    /// for a row whose end is its bytes', `Some(None)` for one that has none.
    fn stated_end(&self, row: &UnitRow) -> Option<Option<usize>> {
        (row.flags & WIRE_END != 0)
            .then(|| self.wire_ends.get(&row.end_key()).map(|&end| end as usize))
    }

    /// The head of the row at `position`.
    #[inline]
    fn head(&self, position: usize, first_produced: u64) -> Option<RowHead> {
        match self.entry(position)? {
            Entry::Held => self.held(position, first_produced).map(RowHead::of),
            Entry::Unit(row) => Some(self.unit_head(&row)),
        }
    }

    /// The head of the entry `row`, with the end the index states for it.
    fn unit_head(&self, row: &UnitRow) -> RowHead {
        let mut head = row.head();
        if let Some(end) = self.stated_end(row) {
            head.wire_end = end;
        }
        head
    }

    /// Read again the unit of `row`, the entry at `position`, for what its rows from
    /// that one on leave when they go.
    fn leavings_of(
        &self,
        row: UnitRow,
        position: usize,
        first_produced: u64,
        source: &dyn UnitBytes,
    ) -> Leavings {
        let produced = |at: usize| first_produced.saturating_add(at as u64);
        let unit = row.unit_key(produced(position));
        let mut heap = 0usize;
        let rows = self
            .read_unit(row, position, first_produced, source, Reading::Declarations)
            .map(|mut read| {
                let of_unit = self.entries.iter_from(position).zip(position..);
                let of_unit = of_unit.map_while(|(member, at)| match member.entry() {
                    Entry::Unit(member) if member.unit_key(produced(at)) == unit => {
                        Some((member, at))
                    }
                    _ => None,
                });
                let mut rows = VecDeque::new();
                for (_, at) in of_unit.filter(|(member, _)| member.leaves()) {
                    if let Some(frame) = read.take(at) {
                        heap = heap.saturating_add(Leavings::heap_of(&frame));
                        rows.push_back((produced(at), frame));
                    }
                }
                rows
            });
        Leavings { unit, rows, heap }
    }

    /// Release the `rows` oldest rows, `first_produced` the oldest of them, and
    /// all that is kept for them. A unit whose last row goes releases its bytes; one
    /// the cut falls in stays readable, so what reading it again needs of its rows
    /// that go is kept ([`Self::cut`]).
    fn release(&mut self, first_produced: u64, rows: usize) {
        let end = first_produced.saturating_add(rows as u64);
        // The unit with rows on both sides of the cut, by its key.
        let cut = match (
            rows.checked_sub(1).map(|last| self.entry(last)),
            self.entry(rows),
        ) {
            (Some(Some(Entry::Unit(last))), Some(Entry::Unit(next)))
                if Some(next.batch_index) == last.batch_index.checked_add(1) =>
            {
                Some(next.unit_key(end))
            }
            _ => None,
        };
        // A unit an earlier cut fell in goes on being read by the facts kept then.
        if cut.is_none_or(|unit| unit >= first_produced) {
            self.cut.clear();
            self.cut_resync = cut
                .and_then(|unit| self.sparse.get(&unit))
                .and_then(|sparse| sparse.resync);
        }
        let mut unit = None;
        let mut logged = None;
        for (row, produced) in self.entries.iter_from(0).zip(first_produced..end) {
            let Entry::Unit(row) = row.entry() else {
                continue;
            };
            let key = row.unit_key(produced);
            if cut == Some(key) {
                let sparse = self.sparse.get(&produced);
                #[cfg(feature = "reassembly")]
                let fate = self.fates.get(&produced).map(|fate| fate.with(Vec::new()));
                #[cfg(not(feature = "reassembly"))]
                let fate: Option<Fate> = None;
                self.cut.push(row.facts(sparse, fate));
            } else if unit != Some(key) {
                unit = Some(key);
                if row.copied() {
                    self.bodies = self.bodies.saturating_sub(row.wire_len as usize);
                    logged = Some(row);
                }
                if row.flags & WIRE_END != 0 {
                    self.wire_ends.remove(&row.end_key());
                }
                if row.in_frames() {
                    self.spans.remove(&row.end_key());
                }
            }
        }
        // Every unit logged before the last of them went before it.
        if let Some(last) = logged {
            self.log
                .release_through(LogPlace::of(last.locator), last.wire_len as usize);
        }
        self.entries.release(rows);
        let held = self.held.iter().take_while(|(row, _)| *row < end);
        let declared = bytes_of(held.map(|(_, frame)| frame.declared_heap()));
        self.declared_bytes = self.declared_bytes.saturating_sub(declared);
        self.held.remove_range(&0..&end);
        self.sparse.remove_range(&0..&end);
        #[cfg(feature = "reassembly")]
        {
            self.fates.remove_range(&0..&end);
            let went = self.joins.forget_before(end);
            self.bodies = self.bodies.saturating_sub(went);
        }
        // Those two are kept by the unit, whose first row can have gone long ago.
        let units = cut.unwrap_or(end);
        let kept = self.kept.iter().take_while(|(unit, _)| *unit < units);
        let kept = bytes_of(kept.map(|(_, kept)| kept.bytes.len()));
        self.bodies = self.bodies.saturating_sub(kept);
        self.kept.remove_range(&0..&units);
        let cut = self.skeletons.iter().take_while(|(unit, _)| *unit < units);
        let cut = bytes_of(cut.map(|(_, cut)| cut.allocated_bytes()));
        self.skeleton_bytes = self.skeleton_bytes.saturating_sub(cut);
        self.skeletons.remove_range(&0..&units);
    }
}

/// What a row says about itself without being decoded: the coordinates, the
/// instant and the flags a list keeps for every row it holds.
///
/// Open-debt item 924 (`docs/dissect-row-index.md`, D2). A reader that needs
/// only these (draining records, ordering rows by packet) reads them here and
/// costs no decode; the fields are the [`PassiveFrame`] fields of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowHead {
    /// [`PassiveFrame::direction`].
    pub direction: Direction,
    /// [`PassiveFrame::stream_offset`].
    pub stream_offset: usize,
    /// [`PassiveFrame::offset_space`].
    pub offset_space: OffsetSpace,
    /// [`PassiveFrame::batch_index`].
    pub batch_index: usize,
    /// [`PassiveFrame::unit_offset`].
    pub unit_offset: usize,
    /// [`PassiveFrame::unit_len`].
    pub unit_len: usize,
    /// [`PassiveFrame::prefix_width`].
    pub prefix_width: usize,
    /// [`PassiveFrame::wire_end`].
    pub wire_end: Option<usize>,
    /// [`PassiveFrame::observed_at_ns`].
    pub observed_at_ns: Option<u64>,
    /// What the message is: [`InboundFrame::kind_code`] of the decoded
    /// message, and `0`, which that numbering reserves for it, for one that did
    /// not decode.
    pub kind: u8,
    /// [`PassiveFrame::decompressed`] is `Some`: the message was read out of an
    /// lz4 batch, so its coordinates index that batch and not the stream.
    pub decompressed: bool,
    /// [`PassiveFrame::exceeds_negotiated_batch`].
    pub exceeds_negotiated_batch: bool,
    /// [`PassiveFrame::inadmissible_on_link`].
    pub inadmissible_on_link: bool,
    /// [`PassiveFrame::resync`] is `Some`.
    pub after_resync: bool,
}

impl RowHead {
    /// The head of a decoded row.
    pub fn of(frame: &PassiveFrame) -> Self {
        Self {
            direction: frame.direction,
            stream_offset: frame.stream_offset,
            offset_space: frame.offset_space,
            batch_index: frame.batch_index,
            unit_offset: frame.unit_offset,
            unit_len: frame.unit_len,
            prefix_width: frame.prefix_width,
            wire_end: frame.wire_end,
            observed_at_ns: frame.observed_at_ns,
            kind: kind_of(frame),
            decompressed: frame.decompressed.is_some(),
            exceeds_negotiated_batch: frame.exceeds_negotiated_batch,
            inadmissible_on_link: frame.inadmissible_on_link,
            after_resync: frame.resync.is_some(),
        }
    }
}

/// [`RowHead::kind`] of a decoded row.
fn kind_of(frame: &PassiveFrame) -> u8 {
    frame.frame.as_ref().map_or(0, InboundFrame::kind_code)
}

/// A [`MessageList`] as a reader reads it: the list and the bytes of the
/// messages it keeps as index entries ([`MessageList::read`]).
///
/// The one way to read a list's rows. A row is handed out as a [`Row`], which
/// a list that keeps the row as an entry decodes for that reader; a reader that
/// needs only what a row says about itself reads its [`RowHead`] and decodes
/// nothing.
#[derive(Clone, Copy)]
pub struct Messages<'a> {
    list: &'a MessageList,
    source: &'a dyn UnitBytes,
    reading: Reading,
}

impl core::fmt::Debug for Messages<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Messages")
            .field("list", self.list)
            .finish_non_exhaustive()
    }
}

impl<'a> Messages<'a> {
    /// These messages for a reader that shows no more than `reach.keep` bytes of
    /// a payload, and is not to pay for the rest.
    ///
    /// Every row reads as it does whole, its lengths and coordinates among it,
    /// but for the payload it ends in: of one that goes on past what was read,
    /// the first `reach.keep` bytes are there and [`PassiveFrame::payload_unread`] says
    /// how many are not. What a row costs is then bound by `reach` and not by the
    /// payload's size. A row whose size is in something else (an extension, a
    /// payload laid out in slices, a large record in front of others, an lz4
    /// batch) is read whole, and so is a row the list keeps decoded, which costs
    /// nothing to hand out.
    #[cfg(feature = "dissect")]
    #[must_use]
    pub fn by_front(self, reach: Reach) -> Self {
        Self {
            reading: Reading::Front(reach),
            ..self
        }
    }

    /// Messages held: [`MessageList::len`].
    #[inline]
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// No message is held.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// [`MessageList::produced`].
    #[inline]
    pub fn produced(&self) -> u64 {
        self.list.produced
    }

    /// [`MessageList::oldest_observed_ns`].
    #[inline]
    pub fn oldest_observed_ns(&self) -> Option<u64> {
        self.list.oldest_observed_ns()
    }

    /// [`MessageList::chain_prefix`].
    #[cfg(feature = "reassembly")]
    pub fn chain_prefix(&self) -> &'a ChainFold {
        &self.list.chain_prefix
    }

    /// The produced-index of the oldest message held.
    fn first_produced(&self) -> u64 {
        self.list.first_produced()
    }

    /// The message at position `index` among those held, oldest first: `None`
    /// past the end, and for a message the list could not read again
    /// ([`Self::try_get`] says why).
    #[inline]
    pub fn get(&self, index: usize) -> Option<Row<'a>> {
        self.try_get(index).ok().flatten()
    }

    /// [`Self::get`], with why a message the list keeps as an index entry could
    /// not be read again: its source no longer holds the unit's bytes, or they
    /// read again otherwise. `Ok(None)` past the end.
    pub fn try_get(&self, index: usize) -> Result<Option<Row<'a>>, ReadAgainRefused> {
        let list: &'a MessageList = self.list;
        let produced = self.first_produced().saturating_add(index as u64);
        match &list.rows {
            Store::Held(log) => Ok(log.get(index).map(|frame| Row::held(frame, produced))),
            Store::Indexed(entries) => {
                entries.row(index, self.first_produced(), self.source, self.reading)
            }
        }
    }

    /// The bytes of the framing unit the message at `index` was read out of,
    /// as they crossed the wire past any length prefix: what the list reads the
    /// message again from (open-debt item 924, D8), or the bytes the list
    /// keeps beside a datagram unit it keeps whole, whose rows are decoded
    /// frames that do not carry the bytes they were read from.
    /// `None` for a stream's unit the list keeps whole, for one whose bodies were
    /// let go ([`Body::LetGo`]) or whose source no longer holds it, and past the
    /// end.
    pub fn unit_bytes(&self, index: usize) -> Option<Cow<'a, [u8]>> {
        self.unit_front(index, usize::MAX)
    }

    /// The first `first` of [`Self::unit_bytes`], all of them when they are no
    /// more.
    pub fn unit_front(&self, index: usize, first: usize) -> Option<Cow<'a, [u8]>> {
        let list: &'a MessageList = self.list;
        let source: &'a dyn UnitBytes = self.source;
        let whole = || {
            list.whole_unit(self.first_produced().saturating_add(index as u64))
                .map(|unit| Cow::Borrowed(up_to(first, unit)))
        };
        match &list.rows {
            Store::Held(log) => log.get(index).and_then(|_| whole()),
            Store::Indexed(entries) => match entries.entry(index)? {
                Entry::Held => whole(),
                Entry::Unit(row) => {
                    let produced = self.first_produced().saturating_add(index as u64);
                    entries.held_unit_bytes(&row, produced, source, first)
                }
            },
        }
    }

    /// The messages held, oldest first.
    #[inline]
    pub fn iter(&self) -> RowIter<'a> {
        self.rows_from(0).iter()
    }

    /// The messages from position `from` on, as a view a reader walks: what one
    /// call added, handed on without a copy.
    #[inline]
    pub fn rows_from(&self, from: usize) -> Rows<'a> {
        Rows {
            messages: *self,
            from,
        }
    }

    /// The head of the message at `index`, decoding nothing; `None` past the
    /// end. What a reader that needs only where a message stands asks for: a
    /// [`Self::get`] of a row a list keeps as an entry reads its whole unit
    /// again (open-debt item 924).
    #[inline]
    pub fn head(&self, index: usize) -> Option<RowHead> {
        self.heads_from(index).next()
    }

    /// The heads of the messages from position `from` on, oldest first: what
    /// a reader that decodes nothing reads.
    pub fn heads_from(&self, from: usize) -> Heads<'a> {
        let len = self.len();
        Heads {
            messages: *self,
            front: from.min(len),
            back: len,
        }
    }
}

impl<'a> IntoIterator for Messages<'a> {
    type Item = Row<'a>;
    type IntoIter = RowIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// One message of a [`MessageList`], as a reader is handed it.
///
/// Reads as the decoded [`PassiveFrame`] through [`Deref`](core::ops::Deref).
/// A reader holds a `Row` for as long as it reads the message and no longer:
/// a list that keeps the message as an index entry (open-debt item 924,
/// `docs/dissect-row-index.md`) decodes it again for the reader, and the `Row`
/// owns that frame. Code that kept a frame of every row of a capture would
/// decode the whole capture at once.
#[derive(Debug)]
pub struct Row<'a> {
    frame: RowFrame<'a>,
    /// The row's produced-index: [`MessageList::produced`] when it was appended.
    produced: u64,
}

/// Where a [`Row`]'s frame is.
#[derive(Debug)]
enum RowFrame<'a> {
    /// In the list, kept whole.
    Held(&'a PassiveFrame),
    /// Decoded again for this reader. Boxed, so a row is a pointer's size
    /// whichever it is.
    Read(Box<PassiveFrame>),
}

impl<'a> Row<'a> {
    #[inline]
    fn held(frame: &'a PassiveFrame, produced: u64) -> Self {
        Self {
            frame: RowFrame::Held(frame),
            produced,
        }
    }

    fn read(frame: PassiveFrame, produced: u64) -> Self {
        Self {
            frame: RowFrame::Read(Box::new(frame)),
            produced,
        }
    }

    /// The row's produced-index: how many messages its list had been appended
    /// before it. Unique in its list and untouched by a front trim, so it is
    /// what a table that names rows across calls keys them by (open-debt item
    /// 924, D9), where a position moves with every trim.
    #[inline]
    pub fn produced(&self) -> u64 {
        self.produced
    }
}

impl core::ops::Deref for Row<'_> {
    type Target = PassiveFrame;

    #[inline]
    fn deref(&self) -> &PassiveFrame {
        match &self.frame {
            RowFrame::Held(frame) => frame,
            RowFrame::Read(frame) => frame,
        }
    }
}

impl AsRef<PassiveFrame> for Row<'_> {
    #[inline]
    fn as_ref(&self) -> &PassiveFrame {
        self
    }
}

/// The messages of a [`Messages`] (or of a [`Rows`] view), oldest first, as
/// [`Row`]s.
///
/// Walking forward, a unit read again is read once for all of its rows: the
/// records it yields wait here until their positions are reached.
pub struct RowIter<'a> {
    walk: Walk<'a>,
}

/// How a [`RowIter`] walks.
enum Walk<'a> {
    /// The chunks of a list that keeps its frames, as slices, and the
    /// produced-indices of the next row from the front and of the one past the
    /// next from the back.
    Held {
        rows: Iter<'a, PassiveFrame>,
        front: u64,
        back: u64,
    },
    /// The entries of a list that keeps index entries, by position.
    Indexed {
        index: &'a Index,
        first_produced: u64,
        source: &'a dyn UnitBytes,
        reading: Reading,
        front: usize,
        back: usize,
        /// The unit last read walking forward, until its rows are taken.
        ahead: Option<ReadAgain>,
    },
}

impl core::fmt::Debug for RowIter<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RowIter")
            .field("left", &self.len())
            .finish_non_exhaustive()
    }
}

impl Clone for RowIter<'_> {
    fn clone(&self) -> Self {
        let walk = match &self.walk {
            Walk::Held { rows, front, back } => Walk::Held {
                rows: rows.clone(),
                front: *front,
                back: *back,
            },
            // The unit read ahead is not copied: it is a saving, and the copy
            // reads the unit again when it reaches it.
            Walk::Indexed {
                index,
                first_produced,
                source,
                reading,
                front,
                back,
                ahead: _,
            } => Walk::Indexed {
                index,
                first_produced: *first_produced,
                source: *source,
                reading: *reading,
                front: *front,
                back: *back,
                ahead: None,
            },
        };
        Self { walk }
    }
}

/// The row at `position` of an indexed walk, taken from `ahead` where its unit
/// was read there, and otherwise read with its unit, which `ahead` then keeps.
fn walk_row<'a>(
    index: &'a Index,
    first_produced: u64,
    source: &dyn UnitBytes,
    reading: Reading,
    position: usize,
    ahead: &mut Option<ReadAgain>,
) -> Option<Row<'a>> {
    let produced = first_produced.saturating_add(position as u64);
    match index.entry(position)? {
        Entry::Held => index
            .held(position, first_produced)
            .map(|frame| Row::held(frame, produced)),
        Entry::Unit(row) => {
            if let Some(frame) = ahead.as_mut().and_then(|unit| unit.take(position)) {
                return Some(Row::read(frame, produced));
            }
            // A unit its source let go of ends the walk: the rows it would hand
            // out are not the ones the capture holds.
            let mut unit = index
                .read_unit(row, position, first_produced, source, reading)
                .ok()?;
            let frame = unit.take(position);
            *ahead = Some(unit);
            frame.map(|frame| Row::read(frame, produced))
        }
    }
}

impl<'a> Iterator for RowIter<'a> {
    type Item = Row<'a>;

    #[inline]
    fn next(&mut self) -> Option<Row<'a>> {
        match &mut self.walk {
            Walk::Held { rows, front, .. } => {
                let frame = rows.next()?;
                let produced = *front;
                *front = produced.saturating_add(1);
                Some(Row::held(frame, produced))
            }
            Walk::Indexed {
                index,
                first_produced,
                source,
                reading,
                front,
                back,
                ahead,
            } => {
                if *front >= *back {
                    return None;
                }
                let position = *front;
                *front = position.saturating_add(1);
                walk_row(index, *first_produced, *source, *reading, position, ahead)
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = match &self.walk {
            Walk::Held { rows, .. } => rows.len(),
            Walk::Indexed { front, back, .. } => back.saturating_sub(*front),
        };
        (left, Some(left))
    }

    fn count(self) -> usize {
        self.len()
    }

    fn last(mut self) -> Option<Row<'a>> {
        self.next_back()
    }

    fn nth(&mut self, n: usize) -> Option<Row<'a>> {
        match &mut self.walk {
            Walk::Held { rows, front, back } => {
                let skipped = (n as u64).min(back.saturating_sub(*front));
                *front = front.saturating_add(skipped);
                let frame = rows.nth(n)?;
                let produced = *front;
                *front = produced.saturating_add(1);
                Some(Row::held(frame, produced))
            }
            Walk::Indexed { front, back, .. } => {
                *front = front.saturating_add(n).min(*back);
                self.next()
            }
        }
    }
}

impl DoubleEndedIterator for RowIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match &mut self.walk {
            Walk::Held { rows, back, .. } => {
                let frame = rows.next_back()?;
                *back = back.saturating_sub(1);
                Some(Row::held(frame, *back))
            }
            Walk::Indexed {
                index,
                first_produced,
                source,
                reading,
                front,
                back,
                ..
            } => {
                if *front >= *back {
                    return None;
                }
                *back = back.saturating_sub(1);
                index
                    .row(*back, *first_produced, *source, *reading)
                    .ok()
                    .flatten()
            }
        }
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        match &mut self.walk {
            Walk::Held { rows, front, back } => {
                let skipped = (n as u64).min(back.saturating_sub(*front));
                *back = back.saturating_sub(skipped);
                let frame = rows.nth_back(n)?;
                *back = back.saturating_sub(1);
                Some(Row::held(frame, *back))
            }
            Walk::Indexed { front, back, .. } => {
                *back = back.saturating_sub(n).max(*front);
                self.next_back()
            }
        }
    }
}

impl ExactSizeIterator for RowIter<'_> {}

impl core::iter::FusedIterator for RowIter<'_> {}

/// The messages of a list from one position on.
///
/// What a door hands a reader of "the messages this call added": the list
/// itself, borrowed with its bytes, and where they begin, so nothing is copied
/// and nothing about how the list stores its rows leaks into the reader. Walked,
/// and nothing else: that is all a reader of these records does, and an
/// accessor no packaged surface asks is one `accessor_reach_census.py` would have
/// to carry.
#[derive(Debug, Clone, Copy)]
pub struct Rows<'a> {
    messages: Messages<'a>,
    from: usize,
}

impl<'a> Rows<'a> {
    /// The messages of the view, oldest first.
    pub fn iter(&self) -> RowIter<'a> {
        let list: &'a MessageList = self.messages.list;
        let walk = match &list.rows {
            Store::Held(log) => {
                let first = self.messages.first_produced();
                Walk::Held {
                    rows: log.iter_from(self.from),
                    front: first.saturating_add(self.from.min(log.len()) as u64),
                    back: first.saturating_add(log.len() as u64),
                }
            }
            Store::Indexed(index) => {
                let len = index.entries.len();
                Walk::Indexed {
                    index,
                    first_produced: self.messages.first_produced(),
                    source: self.messages.source,
                    reading: self.messages.reading,
                    front: self.from.min(len),
                    back: len,
                    ahead: None,
                }
            }
        };
        RowIter { walk }
    }
}

impl<'a> IntoIterator for Rows<'a> {
    type Item = Row<'a>;
    type IntoIter = RowIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The [`RowHead`]s of a list's messages, oldest first
/// ([`Messages::heads_from`]).
#[derive(Debug, Clone)]
pub struct Heads<'a> {
    messages: Messages<'a>,
    front: usize,
    back: usize,
}

impl Heads<'_> {
    #[inline]
    fn at(&self, position: usize) -> Option<RowHead> {
        match &self.messages.list.rows {
            Store::Held(log) => log.get(position).map(RowHead::of),
            Store::Indexed(index) => index.head(position, self.messages.first_produced()),
        }
    }
}

impl Iterator for Heads<'_> {
    type Item = RowHead;

    #[inline]
    fn next(&mut self) -> Option<RowHead> {
        if self.front >= self.back {
            return None;
        }
        let position = self.front;
        self.front = position.saturating_add(1);
        self.at(position)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.back.saturating_sub(self.front);
        (left, Some(left))
    }

    fn nth(&mut self, n: usize) -> Option<RowHead> {
        self.front = self.front.saturating_add(n).min(self.back);
        self.next()
    }
}

impl DoubleEndedIterator for Heads<'_> {
    fn next_back(&mut self) -> Option<RowHead> {
        if self.front >= self.back {
            return None;
        }
        self.back = self.back.saturating_sub(1);
        self.at(self.back)
    }

    /// Without this, the default reads (and decodes) every head it skips: a `take`
    /// of a window read from its end skipped everything after the window one head
    /// at a time.
    fn nth_back(&mut self, n: usize) -> Option<RowHead> {
        self.back = self.back.saturating_sub(n).max(self.front);
        self.next_back()
    }
}

impl ExactSizeIterator for Heads<'_> {}

/// R311y713 (§B10) — what the transport messages a BOUND discarded had said.
///
/// `DissectionDrops::frames` (`wz-capture`) counts them and nothing named them, so a
/// dissection that trimmed a busy flow could not answer the one question the
/// trim raises: was that a hundred keepalives, or the `Close` that explains why
/// the session ended. The count says a bound bit; this says what it bit.
///
/// TRANSPORT messages only. A scouting datagram discarded by the same limit is
/// counted in `DissectionDrops::scouting` (`wz-capture`) and is not censused here,
/// because it is a different message space (`ScoutingFrame`) and folding the
/// two would produce a total that belongs to neither.
///
/// LIVES HERE, beside [`MessageList`], and its buckets are PRIVATE:
/// [`MessageList::discard_oldest`] is the one thing that moves them, so a message
/// cannot go for a bound and not be counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DroppedFrameCensus {
    init: usize,
    open: usize,
    close: usize,
    keep_alive: usize,
    frame: usize,
    fragment: usize,
    join: usize,
    oam: usize,
    network: usize,
    unknown: usize,
    undecodable: usize,
    unread: usize,
}

impl DroppedFrameCensus {
    /// Count a message a bound discarded, by the kind its row says it is
    /// ([`RowHead::kind`]), which needs none of its bytes. Every kind has its arm and
    /// there is none for the rest, so a kind without a count does not compile. A
    /// message this build does not decode was read as unknown, so the accessors are
    /// ungated: a reader of this census need not know which features the binary
    /// carries.
    fn count(&mut self, going: &Going<'_>) {
        let count = match (going.read, FrameKind::of_code(going.head.kind)) {
            (Some(Err(_)), _) => &mut self.unread,
            (_, None) => &mut self.undecodable,
            (_, Some(FrameKind::Init)) => &mut self.init,
            (_, Some(FrameKind::Open)) => &mut self.open,
            (_, Some(FrameKind::Close)) => &mut self.close,
            (_, Some(FrameKind::KeepAlive)) => &mut self.keep_alive,
            (_, Some(FrameKind::Frame)) => &mut self.frame,
            (_, Some(FrameKind::Fragment)) => &mut self.fragment,
            (_, Some(FrameKind::Join)) => &mut self.join,
            (_, Some(FrameKind::Oam)) => &mut self.oam,
            (_, Some(FrameKind::Network)) => &mut self.network,
            (_, Some(FrameKind::Unknown)) => &mut self.unknown,
        };
        *count = count.saturating_add(1);
    }

    /// Session establishment, both halves.
    pub fn init(&self) -> usize {
        self.init
    }

    /// Session opening, both halves.
    pub fn open(&self) -> usize {
        self.open
    }

    /// Session teardown — the one whose loss changes what a reader concludes.
    pub fn close(&self) -> usize {
        self.close
    }

    /// Keepalives, which is what a long trim is usually made of.
    pub fn keep_alive(&self) -> usize {
        self.keep_alive
    }

    /// Data frames.
    pub fn frame(&self) -> usize {
        self.frame
    }

    /// Fragments of one. Structurally present on a build without `reassembly`,
    /// where it stays zero and the messages are counted as [`Self::unknown`].
    pub fn fragment(&self) -> usize {
        self.fragment
    }

    /// R311y608 — the multicast JOIN, which is how a peer announces itself on a
    /// group and therefore the one whose loss changes what a LATER message on
    /// that group is read as.
    pub fn join(&self) -> usize {
        self.join
    }

    /// Transport OAM — operations and maintenance. Its loss matters for the
    /// same reason a JOIN's does: it is a message a peer sends ABOUT the
    /// session rather than through it, so a bound that drops one drops the
    /// explanation for what the next messages do.
    pub fn oam(&self) -> usize {
        self.oam
    }

    /// Bare network bodies on negotiated lowlatency links, without a Frame.
    pub fn network(&self) -> usize {
        self.network
    }

    /// Messages whose MID this reader does not know. Not an error: an unknown
    /// message is a fact about the wire, and a bound discarding one is worth
    /// telling apart from a bound discarding a keepalive.
    pub fn unknown(&self) -> usize {
        self.unknown
    }

    /// Messages this reader had already failed to decode. Kept apart from the
    /// rest: a bound discarding garbage and a bound discarding a `Close` are
    /// different findings.
    pub fn undecodable(&self) -> usize {
        self.undecodable
    }

    /// Messages that had to be read again when a bound discarded them, for what they
    /// declared or for the chain they are a piece of, and could not be: their source
    /// had let their bytes go first.
    pub fn unread(&self) -> usize {
        self.unread
    }

    /// Every discarded message this censused — the figure that must equal
    /// `DissectionDrops::frames` (`wz-capture`), and the assertion that keeps the two
    /// from drifting into two different stories about one trim.
    pub fn total(&self) -> usize {
        bytes_of([
            self.init,
            self.open,
            self.close,
            self.keep_alive,
            self.frame,
            self.fragment,
            self.join,
            self.oam,
            self.network,
            self.unknown,
            self.undecodable,
            self.unread,
        ])
    }
}

/// The first `first` of `bytes`, all of them when they are no more.
fn up_to(first: usize, bytes: &[u8]) -> &[u8] {
    bytes.get(..first).unwrap_or(bytes)
}

/// The sum of counts of one kind (bytes, messages), which saturates rather than wrap.
fn bytes_of(terms: impl IntoIterator<Item = usize>) -> usize {
    terms.into_iter().fold(0, usize::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Open-debt item 924, step 5 -- EVERY SN VERDICT SURVIVES THE CLASS IT IS KEPT
    /// IN, and the class sits in bits no other flag uses.
    ///
    /// The redecode gate reads the verdicts its captures happen to produce back
    /// through the row, and a capture that never duplicates a frame says nothing of
    /// `Duplicate`. This walks the type: the match below has no wildcard, so a
    /// variant added to [`SnVerdict`] does not compile until it is given a class.
    #[test]
    fn every_sn_verdict_survives_the_class_it_is_kept_in() {
        let every = [
            None,
            Some(SnVerdict::Continuous),
            Some(SnVerdict::WithoutResolution),
            Some(SnVerdict::Baseline),
            Some(SnVerdict::Gap {
                missing: 7,
                hole: 1,
            }),
            Some(SnVerdict::Gap {
                missing: u64::MAX,
                hole: u64::MAX,
            }),
            Some(SnVerdict::Duplicate),
            Some(SnVerdict::OutOfWindow),
            Some(SnVerdict::Reordered {
                hole: 3,
                sn: 9,
                remaining: 0,
            }),
            Some(SnVerdict::Reordered {
                hole: u64::MAX,
                sn: u64::MAX,
                remaining: u64::MAX,
            }),
        ];
        for verdict in every {
            if let Some(v) = verdict {
                // Exhaustive on purpose.
                match v {
                    SnVerdict::WithoutResolution
                    | SnVerdict::Baseline
                    | SnVerdict::Continuous
                    | SnVerdict::Gap { .. }
                    | SnVerdict::Duplicate
                    | SnVerdict::OutOfWindow
                    | SnVerdict::Reordered { .. } => {}
                }
            }
            let (class, gap) = sn_class(verdict);
            assert_eq!(
                class << SN_SHIFT & !SN_MASK,
                0,
                "{verdict:?}: class {class} does not fit its bits"
            );
            assert_eq!(sn_verdict_of(class, gap), verdict, "{verdict:?}");
            // Only a verdict with a number keeps anything beside the class.
            assert_eq!(
                gap.is_some(),
                matches!(
                    verdict,
                    Some(SnVerdict::Gap { .. } | SnVerdict::Reordered { .. })
                ),
                "{verdict:?}"
            );
        }
        // And no other flag is in the class's bits.
        for (name, flag) in [
            ("SIDE_B", SIDE_B),
            ("TIMED", TIMED),
            ("OVER_BATCH", OVER_BATCH),
            ("AFTER_RESYNC", AFTER_RESYNC),
            ("DECOMPRESSED", DECOMPRESSED),
            ("FRAGMENT", FRAGMENT),
            ("SPARSE", SPARSE),
            ("HELD", HELD),
            ("LOGGED", LOGGED),
            ("NO_HANDSHAKE", NO_HANDSHAKE),
            ("WIRE_END", WIRE_END),
        ] {
            assert_eq!(flag & SN_MASK, 0, "{name} is in the SN class's bits");
        }
    }
    use crate::chunk_log::CHUNK_ITEMS;

    /// One decoded message, built through the passive observer's own decoder
    /// rather than by naming every field of `PassiveFrame` here -- a fixture
    /// that hand-built one would break on every field this crate adds and
    /// would prove nothing about the type under test.
    fn frame() -> PassiveFrame {
        // A KeepAlive: MID 0x04 with every flag clear.
        frame_with_mid(0x04)
    }

    /// The same, for whichever MID a test needs to land in a named bucket.
    fn frame_with_mid(mid: u8) -> PassiveFrame {
        let mut session = crate::passive::PassiveSession::new();
        let mut out = session.next_datagram_on(
            crate::passive::Direction::A,
            &[mid],
            7,
            crate::passive::LinkHandshake::Absent,
        );
        assert_eq!(
            out.len(),
            1,
            "the fixture must decode, or it proves nothing"
        );
        out.remove(0)
    }

    /// Discard the oldest message of `list` into `census`: whether there was one.
    fn discard(
        list: &mut MessageList,
        source: &dyn UnitBytes,
        census: &mut DroppedFrameCensus,
    ) -> bool {
        list.discard_oldest(source, 1, census, |_, _, _| {}) == 1
    }

    /// Removed from the list and counted are one act: the census a discard is handed
    /// says as many went as the list lost, whether or not the list held as many as
    /// were asked for.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn a_discard_counts_what_it_takes() {
        let mut list = MessageList::new();
        list.append([frame(), frame(), frame()]);
        let mut census = DroppedFrameCensus::default();
        assert_eq!(
            list.discard_oldest(&NoBytes, 0, &mut census, |_, _, _| {}),
            0
        );
        assert_eq!((list.len(), census.total()), (3, 0));
        assert_eq!(
            list.discard_oldest(&NoBytes, 2, &mut census, |_, _, _| {}),
            2
        );
        assert_eq!((list.len(), census.keep_alive(), census.total()), (1, 2, 2));
        assert_eq!(
            list.discard_oldest(&NoBytes, 5, &mut census, |_, _, _| {}),
            1
        );
        assert!(list.is_empty(), "the list no longer holds them");
        assert_eq!((census.keep_alive(), census.total()), (3, 3));
    }

    /// R2102 (open-debt item 524) — THE PRODUCED TOTAL SURVIVES A TRIM, which
    /// is the whole of why it is not `len`.
    ///
    /// # What this discriminates
    ///
    /// The only failure that matters here is a `produced` that moves when a
    /// message LEAVES: an implementation that decremented it, or that returned
    /// `held.len()`, satisfies every other test in this file and destroys the
    /// one property an incremental consumer relies on. So the assertion is not
    /// "produced == 3" on its own — it is the PAIR, `produced` unmoved and
    /// `len` moved, measured across the same trim.
    ///
    /// `produced - len` is asserted by name because that difference is the
    /// arithmetic a consumer performs: it is the produced-index of the oldest
    /// message still here, and therefore how many went past unseen.
    #[test]
    fn the_produced_total_counts_what_a_trim_took_away() {
        let mut list = MessageList::new();
        list.push(frame());
        list.append([frame(), frame()]);
        assert_eq!(list.produced(), 3, "one pushed and two appended");
        assert_eq!(list.len(), 3, "and all three are still held");

        let mut census = DroppedFrameCensus::default();
        assert!(
            discard(&mut list, &NoBytes, &mut census),
            "a message to discard"
        );
        assert_eq!(list.len(), 2, "the trim took one");
        assert_eq!(
            list.produced(),
            3,
            "and the produced total is what it always was -- a counter a trim \
             could move is a counter an incremental reader cannot use"
        );
        assert_eq!(
            list.produced() - list.len() as u64,
            1,
            "so the oldest message still held is produced-index 1, and a \
             consumer whose watermark is 0 knows exactly one went past it"
        );
    }

    /// The other half: the buckets DISCRIMINATE, so a total that moved is not
    /// evidence on its own.
    ///
    /// A census that folded every message into one bucket would satisfy the
    /// test above exactly as well, and would answer the question the census
    /// exists for — was it keepalives, or the `Close` — with a wrong name every
    /// time. Three bytes that must land in three different buckets, asserted as
    /// a SET rather than one at a time.
    ///
    /// The three are chosen for what separates them, and MEASURED rather than
    /// assumed: `0x04` is a whole KeepAlive; `0x1f` is past every MID this
    /// reader knows, so it is `unknown` by construction rather than by a
    /// decoder failing; and a bare `0x03` is a CLOSE whose body is not there,
    /// which this reader reports as `undecodable`. That last one is the pair
    /// the doc on these buckets exists for — a bound discarding garbage and a
    /// bound discarding a `Close` are different findings, and a census that
    /// could not tell them apart would say the wrong one.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn the_census_names_what_it_counted_rather_than_only_how_many() {
        let mut list = MessageList::new();
        for mid in [0x03u8, 0x04, 0x1f] {
            list.push(frame_with_mid(mid));
        }
        let mut census = DroppedFrameCensus::default();
        for _ in 0..3 {
            assert!(
                discard(&mut list, &NoBytes, &mut census),
                "a message to discard"
            );
        }
        assert_eq!(
            (
                census.keep_alive(),
                census.unknown(),
                census.undecodable(),
                census.total()
            ),
            (1, 1, 1, 3),
            "three distinct messages must be named apart: {census:?}"
        );
        assert_eq!(
            census.close(),
            0,
            "and a truncated CLOSE must not be reported as a CLOSE that was \
             read: {census:?}"
        );
    }

    /// An empty list answers that none went rather than panicking — a bound that cannot
    /// be met must not take the capture down with it.
    #[test]
    fn discarding_from_an_empty_list_is_answered_not_panicked() {
        let mut list = MessageList::new();
        assert!(!discard(
            &mut list,
            &NoBytes,
            &mut DroppedFrameCensus::default()
        ));
    }

    /// The row API reads and rewrites in place and has no way to grow or
    /// shrink the list. Asserted through the operations a consumer actually
    /// performs, since "the API has no push" cannot be written as an assertion.
    #[test]
    fn the_list_reads_by_row_and_can_be_rewritten_in_place() {
        let mut list = MessageList::new();
        list.push(frame());
        list.append([frame(), frame()]);
        assert_eq!(list.len(), 3);
        assert_eq!(
            list.read(&NoBytes).get(0).expect("a frame").stream_offset,
            7
        );
        // A restatement of where the rows stand, which is what a TLS flow's
        // records need and which does not change the length.
        list.restate_from(0, &mut |_, offset, end| (offset + 1, end));
        assert!(list.read(&NoBytes).iter().all(|f| f.stream_offset == 8));
        assert_eq!(list.len(), 3, "a rewrite cannot grow or shrink the list");
    }

    /// R2109 (open-debt item 528) — A TRIMMED LIST STILL READS WHOLE.
    ///
    /// Alternating a discard with a push walks the front of the store along;
    /// with the rows in one ring that was what wrapped it. The count every
    /// consumer reads must stay the list's.
    #[test]
    fn a_list_that_has_wrapped_its_ring_still_hands_back_every_message() {
        let mut list = MessageList::new();
        let mut census = DroppedFrameCensus::default();
        for _ in 0..8 {
            list.push(frame());
        }
        // Enough cycles to carry the head past the end of the buffer several
        // times over, which is the state `remove(0)` could never produce.
        for _ in 0..64 {
            assert!(
                discard(&mut list, &NoBytes, &mut census),
                "the list is not empty"
            );
            list.push(frame());
        }
        assert_eq!(census.total(), 64, "every discard was accounted for");
        assert_eq!(list.len(), 8, "a discard and a push leave the length alone");
        assert_eq!(
            list.read(&NoBytes).iter().count(),
            8,
            "and the iterator agrees with it"
        );
        assert_eq!(
            list.produced(),
            8 + 64,
            "a trim never moves `produced`, which is what a watermark reads"
        );
    }

    /// Open-debt item 924 — EVERY POSITION READS THE ROW THE ITERATOR READS,
    /// across chunk boundaries and while the front is being released.
    ///
    /// A position is found by arithmetic over the first chunk's length and the
    /// fixed size of the others ([`ChunkLog`]); an off-by-one there hands back a
    /// neighbour of the row asked for, with no error. So each row carries its own
    /// number, and the list is grown past several chunks, trimmed into the
    /// middle of one, and grown again, with every position, the forward and the
    /// backward iteration compared against the numbers that should be there.
    #[test]
    fn every_position_reads_the_row_the_iterator_reads_across_chunks() {
        fn numbered(n: usize) -> PassiveFrame {
            let mut f = frame();
            f.stream_offset = n;
            f
        }
        fn check(list: &MessageList, want: core::ops::Range<usize>) {
            let list = list.read(&NoBytes);
            let want: Vec<usize> = want.collect();
            assert_eq!(list.len(), want.len());
            let by_position: Vec<usize> = (0..list.len())
                .map(|i| list.get(i).expect("in range").stream_offset)
                .collect();
            assert_eq!(by_position, want, "by position");
            let forward: Vec<usize> = list.iter().map(|f| f.stream_offset).collect();
            assert_eq!(forward, want, "forward");
            let mut backward: Vec<usize> = list.iter().rev().map(|f| f.stream_offset).collect();
            backward.reverse();
            assert_eq!(backward, want, "backward");
            assert_eq!(list.iter().len(), want.len(), "the iterator's exact size");
            assert!(list.get(list.len()).is_none(), "past the end is nothing");
            assert_eq!(list.get(0).map(|f| f.stream_offset), want.first().copied());
            assert_eq!(
                list.iter().next_back().map(|f| f.stream_offset),
                want.last().copied()
            );
            // From a position: the chunk's first row, its last, a row in the
            // middle, the end and past it.
            // Skipping: what `iter().enumerate().skip(n)` relies on, which a
            // slice answers without walking and so must this. Into the first
            // run, across a chunk, into the middle, and into the LAST chunk,
            // where the runs passed on the way must not be read again.
            let ends = [want.len().saturating_sub(1), want.len().saturating_sub(5)];
            for n in [
                0,
                1,
                CHUNK_ITEMS - 1,
                CHUNK_ITEMS,
                CHUNK_ITEMS + 1,
                want.len() / 2,
            ]
            .into_iter()
            .chain(ends)
            {
                assert_eq!(
                    list.iter().nth(n).map(|f| f.stream_offset),
                    want.get(n).copied(),
                    "nth {n}"
                );
                assert_eq!(
                    list.iter().nth_back(n).map(|f| f.stream_offset),
                    want.len().checked_sub(n + 1).map(|i| want[i]),
                    "nth_back {n}"
                );
                let mut it = list.iter();
                let _ = it.nth(n);
                assert_eq!(
                    it.len(),
                    want.len().saturating_sub(n + 1),
                    "left after nth {n}"
                );
                let rest: Vec<usize> = it.map(|f| f.stream_offset).collect();
                assert_eq!(rest, want.get(n + 1..).unwrap_or(&[]), "after nth {n}");
                let mut it = list.iter();
                let _ = it.nth_back(n);
                let kept = want.len().saturating_sub(n + 1);
                assert_eq!(it.len(), kept, "left after nth_back {n}");
                let rest: Vec<usize> = it.map(|f| f.stream_offset).collect();
                assert_eq!(rest, &want[..kept], "after nth_back {n}");
            }
            assert!(list.iter().nth(want.len()).is_none(), "nth past the end");
            for from in [
                0,
                1,
                CHUNK_ITEMS - 1,
                CHUNK_ITEMS,
                want.len() / 2,
                want.len(),
                want.len() + 3,
            ] {
                let tail = want.get(from..).unwrap_or(&[]);
                let read: Vec<usize> = list
                    .rows_from(from)
                    .iter()
                    .map(|f| f.stream_offset)
                    .collect();
                assert_eq!(read, tail, "from {from}");
                let mut back: Vec<usize> = list
                    .rows_from(from)
                    .iter()
                    .rev()
                    .map(|f| f.stream_offset)
                    .collect();
                back.reverse();
                assert_eq!(back, tail, "from {from}, backward");
                assert_eq!(
                    list.rows_from(from).iter().len(),
                    tail.len(),
                    "from {from}, counted"
                );
            }
        }
        let mut list = MessageList::new();
        let mut census = DroppedFrameCensus::default();
        let grown = 3 * CHUNK_ITEMS + 17;
        list.append((0..grown).map(numbered));
        check(&list, 0..grown);
        // Into the middle of the second chunk, so the first chunk is gone and the
        // new first is a partial one.
        let trimmed = CHUNK_ITEMS + 300;
        for _ in 0..trimmed {
            assert!(discard(&mut list, &NoBytes, &mut census), "held");
        }
        check(&list, trimmed..grown);
        let regrown = grown + 2 * CHUNK_ITEMS;
        list.append((grown..regrown).map(numbered));
        check(&list, trimmed..regrown);
        // And down to nothing, which must leave a list that grows again.
        while discard(&mut list, &NoBytes, &mut census) {}
        check(&list, 0..0);
        list.push(numbered(5));
        check(&list, 5..6);
        assert_eq!(census.total(), regrown);
    }

    /// Datagrams of one, two and three keep-alives and one that does not
    /// decode, `n` of them.
    fn datagrams(n: usize) -> Vec<Vec<u8>> {
        (0..n)
            .map(|k| match k % 4 {
                0 => alloc::vec![0x04],
                1 => alloc::vec![0x04, 0x04],
                2 => alloc::vec![0x04, 0x04, 0x04],
                _ => alloc::vec![0x1f, 0xff, 0x00],
            })
            .collect()
    }

    /// `units` read by one session into a list that logs them (by their place
    /// in `container` when it is given, which holds them back to back) and by
    /// another into a list that keeps them whole.
    fn logged_and_whole(
        units: &[Vec<u8>],
        handshake: LinkHandshake,
        container: Option<&[u8]>,
    ) -> (MessageList, MessageList) {
        logged_and_whole_ending(units, handshake, container, |_| None, |_| false)
    }

    /// The records of a unit no entry can stand for: each one inadmissible on
    /// its link, as the session writes it of a record its link does not carry.
    /// Both lists of a pair are given the same, so the one that logs keeps the
    /// unit whole and the pair still reads alike.
    fn refuse(frames: &mut [PassiveFrame]) {
        for frame in frames {
            frame.inadmissible_on_link = true;
        }
    }

    /// [`logged_and_whole`], with the records of the unit of packet `k` given
    /// the end `end(k)` says, as a layer below that framed the unit does, and
    /// the unit of packet `k` one no entry can stand for where `refused(k)`
    /// ([`refuse`]).
    fn logged_and_whole_ending(
        units: &[Vec<u8>],
        handshake: LinkHandshake,
        container: Option<&[u8]>,
        end: impl Fn(usize) -> Option<usize>,
        refused: impl Fn(usize) -> bool,
    ) -> (MessageList, MessageList) {
        let mut logging = crate::passive::PassiveSession::new();
        let mut keeping = crate::passive::PassiveSession::new();
        let (mut logged, mut whole) = (MessageList::new(), MessageList::new());
        let mut place = 0;
        for (packet, unit) in units.iter().enumerate() {
            let direction = if packet % 3 == 0 {
                Direction::B
            } else {
                Direction::A
            };
            let _ = logging.observe_at_nanos(1_000 * packet as u64);
            let _ = keeping.observe_at_nanos(1_000 * packet as u64);
            if let Some(mut read) =
                logging.next_datagram_unit_on(direction, unit, packet, handshake)
            {
                for frame in &mut read.frames {
                    frame.wire_end = end(packet);
                }
                if refused(packet) {
                    refuse(&mut read.frames);
                }
                logged.push_datagram(read, unit, container.map(|_| place), handshake);
            }
            let mut kept = keeping.next_datagram_on(direction, unit, packet, handshake);
            for frame in &mut kept {
                frame.wire_end = end(packet);
            }
            if refused(packet) {
                refuse(&mut kept);
            }
            whole.append(kept);
            place += unit.len();
        }
        (logged, whole)
    }

    /// Every row and head of `logged`, read with `source`, as `whole` holds it.
    fn assert_reads_as_whole(logged: &MessageList, whole: &MessageList, source: &dyn UnitBytes) {
        let (rows, kept) = (logged.read(source), whole.read(&NoBytes));
        assert_eq!(rows.len(), kept.len());
        assert_eq!(rows.produced(), kept.produced());
        for (k, (row, want)) in rows.iter().zip(kept.iter()).enumerate() {
            assert_eq!(
                alloc::format!("{:?}", *row),
                alloc::format!("{:?}", *want),
                "row {k}"
            );
            assert_eq!(
                rows.heads_from(k).next(),
                Some(RowHead::of(&want)),
                "head {k}"
            );
            assert_eq!(
                alloc::format!("{:?}", *rows.get(k).expect("a row")),
                alloc::format!("{:?}", *want)
            );
        }
    }

    /// The bytes a list's unit log holds allocated.
    fn logged_allocation(list: &MessageList) -> usize {
        match &list.rows {
            Store::Held(_) => 0,
            Store::Indexed(index) => index.log.allocated(),
        }
    }

    /// Open-debt item 924, step 4c — a list of datagrams kept as entries reads
    /// as one kept whole, row for row and head for head, on a link with a
    /// handshake and on one without, logged with a copy and logged by place in a
    /// lent container; and the lent one keeps no copy.
    #[test]
    fn a_datagram_list_kept_as_entries_reads_as_one_kept_whole() {
        let units = datagrams(64);
        let container: Vec<u8> = units.concat();
        for handshake in [LinkHandshake::Present, LinkHandshake::Absent] {
            let (logged, whole) = logged_and_whole(&units, handshake, None);
            assert!(
                matches!(logged.rows, Store::Indexed(_)),
                "the units became entries"
            );
            assert!(
                logged_allocation(&logged) >= container.len(),
                "a copy is logged"
            );
            assert_reads_as_whole(&logged, &whole, &NoBytes);

            let (lent, whole) = logged_and_whole(&units, handshake, Some(&container));
            assert_eq!(logged_allocation(&lent), 0, "a lent unit keeps no copy");
            let source = Datagrams {
                container: Some(&container),
            };
            assert_reads_as_whole(&lent, &whole, &source);
        }
    }

    /// `units` read as [`logged_and_whole`] reads them (a unit of packet `k` goes
    /// to direction B when `k` is a multiple of three, to A otherwise), but the
    /// logging list keeps each by its place in the stream of its direction, which
    /// holds them back to back. With `masked`, the stream holds each as a masked
    /// frame's tail does: a four-byte key (a different one for each unit) and the
    /// unit XORed with it. The unit of packet `k` is one no entry can stand for
    /// where `refused(k)` ([`refuse`]). Returns both lists and the two streams.
    fn streamed_and_whole(
        units: &[Vec<u8>],
        handshake: LinkHandshake,
        masked: bool,
        refused: impl Fn(usize) -> bool,
    ) -> (MessageList, MessageList, TwoStreams) {
        let mut logging = crate::passive::PassiveSession::new();
        let mut keeping = crate::passive::PassiveSession::new();
        let (mut streamed, mut whole) = (MessageList::new(), MessageList::new());
        let mut streams = [Vec::new(), Vec::new()];
        for (packet, unit) in units.iter().enumerate() {
            let direction = if packet % 3 == 0 {
                Direction::B
            } else {
                Direction::A
            };
            let seat = usize::from(direction == Direction::B);
            let _ = logging.observe_at_nanos(1_000 * packet as u64);
            let _ = keeping.observe_at_nanos(1_000 * packet as u64);
            let at = if masked {
                let key = [packet as u8 | 1, 0x5A, 0xC3 ^ packet as u8, 0x0F];
                streams[seat].extend_from_slice(&key);
                let at = streams[seat].len();
                streams[seat].extend(unit.iter().zip(key.iter().cycle()).map(|(b, k)| b ^ k));
                at
            } else {
                let at = streams[seat].len();
                streams[seat].extend_from_slice(unit);
                at
            };
            if let Some(mut read) =
                logging.next_datagram_unit_on(direction, unit, packet, handshake)
            {
                if refused(packet) {
                    refuse(&mut read.frames);
                }
                streamed.push_datagram_in_stream(read, at, unit, masked, handshake);
            }
            let mut kept = keeping.next_datagram_on(direction, unit, packet, handshake);
            if refused(packet) {
                refuse(&mut kept);
            }
            whole.append(kept);
        }
        (streamed, whole, TwoStreams(streams))
    }

    /// A unit whose bytes are the stream's own is kept by where it stands, logs
    /// nothing, and reads as one kept whole; before the stream releases the bytes
    /// before an offset the list takes over the units that stand there, so every
    /// row still reads as it did from a stream that no longer holds those bytes.
    ///
    /// A masked unit is the same with its key: the four bytes before it are part
    /// of what the stream must hold, so the unit counts as standing from the key,
    /// and one whose key is released with its payload still held is taken over
    /// rather than read with a key that is gone.
    #[test]
    fn a_unit_in_the_stream_logs_nothing_and_is_kept_before_the_stream_lets_go() {
        let units = datagrams(96);
        for (handshake, masked) in [
            (LinkHandshake::Present, false),
            (LinkHandshake::Absent, false),
            (LinkHandshake::Present, true),
            (LinkHandshake::Absent, true),
        ] {
            let (mut streamed, whole, source) =
                streamed_and_whole(&units, handshake, masked, |_| false);
            assert!(
                matches!(streamed.rows, Store::Indexed(_)),
                "the units became entries"
            );
            assert_eq!(
                logged_allocation(&streamed),
                0,
                "a unit in the stream is not copied"
            );
            assert_reads_as_whole(&streamed, &whole, &source);

            let oldest = |list: &MessageList| {
                [Direction::A, Direction::B].map(|d| list.oldest_source_offset(d, usize::MAX))
            };
            assert_eq!(
                oldest(&streamed),
                [Some(0), Some(0)],
                "both directions read the stream"
            );

            // Direction A lets go of its first 60 bytes: the units standing there
            // are taken over first, and the stream then holds nothing of them.
            let cut = 60;
            streamed
                .keep_before(Direction::A, cut, &source)
                .expect("the stream still holds the units");
            let [oldest_a, oldest_b] = oldest(&streamed);
            assert!(
                oldest_a.is_some_and(|at| at >= cut),
                "A reads from {oldest_a:?}"
            );
            assert_eq!(oldest_b, Some(0), "B was not released");
            let mut released = TwoStreams(source.0.clone());
            released.0[0][..cut].fill(0);
            assert_reads_as_whole(&streamed, &whole, &released);
        }
    }

    /// [`streamed_and_whole`] for units joined out of two stretches of the stream,
    /// as a message fragmented into two frames is: each unit's first half stands in
    /// one frame and its second in another, with the bytes of a control frame
    /// between them, and one of the two frames is masked (the first for an even
    /// packet, the second for an odd one). The list keeps the stretches once for
    /// the unit. The unit of packet `k` is one no entry can stand for where
    /// `refused(k)` ([`refuse`]).
    fn framed_and_whole(
        units: &[Vec<u8>],
        handshake: LinkHandshake,
        refused: impl Fn(usize) -> bool,
    ) -> (MessageList, MessageList, TwoStreams) {
        let mut logging = crate::passive::PassiveSession::new();
        let mut keeping = crate::passive::PassiveSession::new();
        let (mut framed, mut whole) = (MessageList::new(), MessageList::new());
        let mut streams = [Vec::new(), Vec::new()];
        for (packet, unit) in units.iter().enumerate() {
            let direction = if packet % 3 == 0 {
                Direction::B
            } else {
                Direction::A
            };
            let seat = usize::from(direction == Direction::B);
            let _ = logging.observe_at_nanos(1_000 * packet as u64);
            let _ = keeping.observe_at_nanos(1_000 * packet as u64);
            let (head, tail) = unit.split_at(unit.len() / 2);
            let mut spans = Vec::new();
            for (half, bytes) in [head, tail].into_iter().enumerate() {
                // A frame header's worth of bytes the unit does not read, and for
                // the second frame a control frame in front of it as well.
                streams[seat].extend_from_slice(&[0xEE, 0xEE]);
                if half == 1 {
                    streams[seat].extend_from_slice(&[0xDD, 0xDD, 0xDD]);
                }
                let masked = (packet + half) % 2 == 0;
                if masked {
                    let key = [packet as u8 | 1, 0x5A, 0xC3 ^ half as u8, 0x0F];
                    streams[seat].extend_from_slice(&key);
                    spans.push(StreamSpan {
                        at: streams[seat].len(),
                        len: bytes.len() as u32,
                        masked,
                    });
                    streams[seat].extend(bytes.iter().zip(key.iter().cycle()).map(|(b, k)| b ^ k));
                } else {
                    spans.push(StreamSpan {
                        at: streams[seat].len(),
                        len: bytes.len() as u32,
                        masked,
                    });
                    streams[seat].extend_from_slice(bytes);
                }
            }
            if let Some(mut read) =
                logging.next_datagram_unit_on(direction, unit, packet, handshake)
            {
                if refused(packet) {
                    refuse(&mut read.frames);
                }
                let stretches = Stretches::new(spans).expect("a unit stands in a stretch");
                framed.push_datagram_in_frames(read, stretches, unit, handshake);
            }
            let mut kept = keeping.next_datagram_on(direction, unit, packet, handshake);
            if refused(packet) {
                refuse(&mut kept);
            }
            whole.append(kept);
        }
        (framed, whole, TwoStreams(streams))
    }

    /// A unit joined out of several stretches of the stream is kept by where they
    /// stand (once for the unit, so a unit of three rows holds one list of them),
    /// logs nothing, reads as one kept whole, is taken over before a release that
    /// takes the first stretch's bytes or its key, and lets its stretches go with
    /// its last row.
    #[test]
    fn a_unit_in_several_stretches_logs_nothing_and_reads_as_one_kept_whole() {
        let units = datagrams(96);
        for handshake in [LinkHandshake::Present, LinkHandshake::Absent] {
            let (mut framed, whole, source) = framed_and_whole(&units, handshake, |_| false);
            assert!(
                matches!(framed.rows, Store::Indexed(_)),
                "the units became entries"
            );
            assert_eq!(
                logged_allocation(&framed),
                0,
                "a unit in the stream is not copied"
            );
            let Store::Indexed(index) = &framed.rows else {
                unreachable!("checked above");
            };
            assert_eq!(index.spans.len(), 96, "the stretches are kept once a unit");
            assert!(framed.memory().sparse > 0, "and the report counts them");
            assert_reads_as_whole(&framed, &whole, &source);

            // Direction A lets go of its first 60 bytes: units whose first
            // stretch (or its key) stands there are taken over, the rest read
            // from stretches that still stand, and every row still reads.
            let cut = 60;
            framed
                .keep_before(Direction::A, cut, &source)
                .expect("the stream still holds the stretches");
            let oldest_a = framed.oldest_source_offset(Direction::A, usize::MAX);
            assert!(
                oldest_a.is_some_and(|at| at >= cut),
                "A reads from {oldest_a:?}"
            );
            let mut released = TwoStreams(source.0.clone());
            released.0[0][..cut].fill(0);
            assert_reads_as_whole(&framed, &whole, &released);

            let mut census = DroppedFrameCensus::default();
            let mut kept_whole = whole;
            while !framed.is_empty() {
                assert!(discard(&mut framed, &released, &mut census), "a row");
                assert!(discard(&mut kept_whole, &NoBytes, &mut census), "a row");
                assert_reads_as_whole(&framed, &kept_whole, &released);
            }
            let Store::Indexed(index) = &framed.rows else {
                unreachable!("still an index");
            };
            assert!(index.spans.is_empty(), "an empty list keeps no stretches");
        }
    }

    /// A unit no entry can stand for is kept whole and keeps its bytes beside
    /// its rows, on each of the three doors (a datagram's, a unit that stands in
    /// a stream, masked or not, and one joined out of several stretches): the
    /// list still reads as one kept whole, every row answers `unit_bytes` with
    /// the unit it was read out of, logged or kept whole, and the bytes kept
    /// beside a unit are counted and go with its last row.
    #[test]
    fn a_unit_kept_whole_keeps_its_bytes_on_every_door() {
        let units = datagrams(60);
        let refused = |packet: usize| packet % 5 == 1;
        let handshake = LinkHandshake::Present;
        let doors: [(&str, (MessageList, MessageList, TwoStreams)); 4] = [
            ("datagram", {
                let (logged, whole) =
                    logged_and_whole_ending(&units, handshake, None, |_| None, refused);
                (logged, whole, TwoStreams([Vec::new(), Vec::new()]))
            }),
            (
                "stream",
                streamed_and_whole(&units, handshake, false, refused),
            ),
            (
                "masked",
                streamed_and_whole(&units, handshake, true, refused),
            ),
            ("frames", framed_and_whole(&units, handshake, refused)),
        ];
        for (door, (mut list, mut whole, source)) in doors {
            let Store::Indexed(index) = &list.rows else {
                panic!("{door}: the units became entries");
            };
            assert!(
                !index.held.is_empty(),
                "{door}: the refused units are kept whole"
            );
            assert!(
                index.held.len() < list.len(),
                "{door}: and the others are entries"
            );
            assert_eq!(
                list.whole_units.len(),
                (0..units.len()).filter(|&k| refused(k)).count(),
                "{door}: one kept unit for each refused one"
            );
            assert_reads_as_whole(&list, &whole, &source);

            let rows = list.read(&source);
            for k in 0..rows.len() {
                let unit = &units[whole.read(&NoBytes).get(k).expect("a row").stream_offset];
                assert_eq!(
                    rows.unit_bytes(k).as_deref(),
                    Some(unit.as_slice()),
                    "{door}: row {k} reads its unit"
                );
            }
            let kept: usize = list.whole_units.values().map(|(_, b)| b.len()).sum();
            assert!(
                list.memory().unit_log >= kept && kept > 0,
                "{door}: the kept bytes are counted"
            );

            let mut census = DroppedFrameCensus::default();
            while !list.is_empty() {
                assert!(discard(&mut list, &source, &mut census), "a row");
                assert!(discard(&mut whole, &NoBytes, &mut census), "a row");
                assert_reads_as_whole(&list, &whole, &source);
            }
            assert!(
                list.whole_units.is_empty(),
                "{door}: an empty list keeps no unit's bytes"
            );
        }
    }

    /// A lent unit is read where the container holds it: a reader that does
    /// not hand the container in has no bytes to read it from.
    #[test]
    fn a_lent_datagram_read_without_its_container_is_refused() {
        let units = datagrams(4);
        let container: Vec<u8> = units.concat();
        let (lent, _) = logged_and_whole(&units, LinkHandshake::Present, Some(&container));
        let read = lent.read(&NoBytes);
        assert!(
            matches!(read.try_get(0), Err(ReadAgainRefused::LogGone { .. })),
            "{:?}",
            read.try_get(0).map(|row| row.is_some())
        );
        assert!(read.get(0).is_none(), "a refused row is no message");
    }

    /// Discarding a unit's last row releases its logged bytes, and what stays
    /// reads as it did, including a unit a discard cut.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn discarding_a_datagram_releases_its_bytes_and_keeps_the_rest_readable() {
        // Enough units that the log is mostly chunks of its largest size: what a
        // release can give back is whole chunks, so the one the front is in stays.
        let units = datagrams(200_000);
        let (mut logged, mut whole) = logged_and_whole(&units, LinkHandshake::Present, None);
        let before = logged_allocation(&logged);
        let mut census = DroppedFrameCensus::default();
        // Most of the 350,000 rows, and an odd count, so the front is left inside
        // a unit of several rows.
        for _ in 0..300_001 {
            assert!(discard(&mut logged, &NoBytes, &mut census), "a row");
            assert!(discard(&mut whole, &NoBytes, &mut census), "a row");
        }
        assert!(
            logged_allocation(&logged) < before / 2,
            "the discarded units' bytes went"
        );
        assert_reads_as_whole(&logged, &whole, &NoBytes);
        while discard(&mut logged, &NoBytes, &mut census) {}
        assert_eq!(logged_allocation(&logged), 0, "an empty list logs nothing");
    }

    /// Every row still held reads as it did after EVERY discard, from the
    /// first to the last: a release that came before a unit's last row went
    /// shows only when the unit cut is the last its chunk holds, which the last
    /// unit of a log always is.
    #[test]
    fn every_discard_leaves_every_row_still_held_readable() {
        // Counts whose last unit is one of three rows, one inside the first
        // chunk and one past it.
        for (count, handshake) in [(95, LinkHandshake::Present), (231, LinkHandshake::Absent)] {
            let units = datagrams(count);
            let (mut logged, mut whole) = logged_and_whole(&units, handshake, None);
            let mut census = DroppedFrameCensus::default();
            while !logged.is_empty() {
                assert!(discard(&mut logged, &NoBytes, &mut census), "a row");
                assert!(discard(&mut whole, &NoBytes, &mut census), "a row");
                assert_reads_as_whole(&logged, &whole, &NoBytes);
            }
            assert_eq!(logged_allocation(&logged), 0, "an empty list logs nothing");
        }
    }

    /// Rows kept as decoded frames, alone and among entries, and the ends a layer
    /// below gave units go with the rows let go of together as with rows discarded
    /// one by one.
    #[test]
    fn whole_rows_and_ends_go_with_the_rows_let_go_of_together() {
        let units = datagrams(95);
        let end = |k: usize| (k % 5 != 4).then_some(10_000 + 7 * k);
        let refused = |k: usize| k % 7 < 2;
        let read = || logged_and_whole_ending(&units, LinkHandshake::Present, None, end, refused);
        for step in [1, 2, 3, 7, 50] {
            let ((mut logged, mut whole), (mut single, _)) = (read(), read());
            let mut census = DroppedFrameCensus::default();
            while !logged.is_empty() {
                let rows = step.min(logged.len() as u64);
                for list in [&mut logged, &mut whole] {
                    let mut left = step;
                    let went = list.release_while(
                        &NoBytes,
                        |_| {
                            left = left.wrapping_sub(1);
                            left < step
                        },
                        |_, _, _| panic!("nothing was declared"),
                    );
                    assert_eq!(went, rows, "by {step}");
                }
                for _ in 0..rows {
                    assert!(discard(&mut single, &NoBytes, &mut census), "a row");
                }
                assert_reads_as_whole(&logged, &whole, &NoBytes);
                assert_eq!(logged.body_bytes(), single.body_bytes(), "by {step}");
                assert!(logged_allocation(&logged) <= logged_allocation(&single));
                assert_eq!(logged.oldest_observed_ns(), single.oldest_observed_ns());
                let (Store::Indexed(logged), Store::Indexed(single)) = (&logged.rows, &single.rows)
                else {
                    panic!("entries");
                };
                assert_eq!(logged.wire_ends.len(), single.wire_ends.len(), "by {step}");
                assert_eq!(logged.held.len(), single.held.len(), "by {step}");
            }
            assert_eq!(logged.body_bytes() + whole.body_bytes(), 0, "by {step}");
            assert!(logged.whole_units.is_empty() && logged.whole_bodies.is_empty());
        }
    }

    /// The ends of units a layer below framed (a WebSocket message's end in
    /// its TCP stream) read back with every row and head, through every
    /// discard; the last row of a unit lets its end go, and a unit whose
    /// records disagree on their end is kept whole rather than given one.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn a_unit_framed_below_keeps_its_end_through_every_discard() {
        let units = datagrams(95);
        let end = |k: usize| (k % 5 != 4).then_some(10_000 + 7 * k);
        let (mut logged, mut whole) =
            logged_and_whole_ending(&units, LinkHandshake::Present, None, end, |_| false);
        let Store::Indexed(index) = &logged.rows else {
            panic!("the units became entries");
        };
        assert!(index.held.is_empty(), "every unit is an entry");
        assert_eq!(
            index.wire_ends.len(),
            (0..95).filter(|&k| end(k).is_some()).count(),
            "one end per unit that has one"
        );
        let mut census = DroppedFrameCensus::default();
        assert_reads_as_whole(&logged, &whole, &NoBytes);
        while !logged.is_empty() {
            assert!(discard(&mut logged, &NoBytes, &mut census), "a row");
            assert!(discard(&mut whole, &NoBytes, &mut census), "a row");
            assert_reads_as_whole(&logged, &whole, &NoBytes);
        }
        let Store::Indexed(index) = &logged.rows else {
            panic!("still an index");
        };
        assert!(index.wire_ends.is_empty(), "an empty list keeps no end");

        // Records of one unit that disagree on their end.
        let mut session = crate::passive::PassiveSession::new();
        let mut list = MessageList::new();
        let mut read = session
            .next_datagram_unit_on(Direction::A, &units[2], 0, LinkHandshake::Present)
            .expect("a unit");
        for (k, frame) in read.frames.iter_mut().enumerate() {
            frame.wire_end = Some(100 + k);
        }
        list.push_datagram(read, &units[2], None, LinkHandshake::Present);
        assert!(
            matches!(&list.rows, Store::Held(rows) if rows.len() == 3),
            "kept whole"
        );
    }

    /// Both directions of a byte stream, as a list's source.
    struct TwoStreams([Vec<u8>; 2]);

    impl UnitBytes for TwoStreams {
        fn stream_bytes(
            &self,
            direction: Direction,
            from: usize,
            to: usize,
        ) -> Option<Cow<'_, [u8]>> {
            self.0[usize::from(direction == Direction::B)]
                .get(from..to)
                .map(Cow::Borrowed)
        }
    }

    /// Open-debt item 924, step 4c — A RESTATED STREAM LIST. Units framed in
    /// one byte space and stated in another (a TLS flow's plaintext and the
    /// records that carried it) read, row for row and head for head, as the
    /// same units kept whole and restated alike, before and through every
    /// discard: an entry is still read from where it was read, stands where
    /// it was restated to, ends where it was restated to end (or nowhere),
    /// and its unit's end goes with the unit's last row. The oldest source
    /// offset is the locator's, not the restated anchor's.
    #[test]
    fn a_restated_stream_list_reads_as_one_kept_whole_and_restated_alike() {
        // Per direction, framed units of one to three keep-alives.
        let stream = |seed: usize| -> Vec<u8> {
            let mut out = Vec::new();
            for k in 0..40 {
                let unit = alloc::vec![0x04u8; (k + seed) % 3 + 1];
                out.extend_from_slice(&(unit.len() as u16).to_le_bytes());
                out.extend_from_slice(&unit);
            }
            out
        };
        let source = TwoStreams([stream(0), stream(1)]);
        let mut session = crate::passive::PassiveSession::new();
        let mut keeping = crate::passive::PassiveSession::new();
        let (mut indexed, mut whole) = (MessageList::new(), MessageList::new());
        for direction in [Direction::A, Direction::B] {
            let bytes = &source.0[usize::from(direction == Direction::B)];
            session.push(direction, bytes);
            keeping.push(direction, bytes);
            while let Ok(unit) = session.next_unit_with(direction, &|_| None) {
                indexed.push_unit(unit, &source);
            }
            while let Ok(unit) = keeping.next_unit_with(direction, &|_| None) {
                whole.append(unit.frames);
            }
        }
        assert!(matches!(indexed.rows, Store::Indexed(_)), "entries");
        assert_eq!(
            indexed.oldest_source_offset(Direction::B, usize::MAX),
            Some(2)
        );
        assert_eq!(
            indexed.oldest_source_offset(Direction::B, 1),
            None,
            "direction A's rows come first"
        );
        // A unit stands at ten thousand past twice its offset, by direction,
        // and ends nowhere when its unrestated end is a multiple of seven.
        let mut restate = |direction: Direction, offset: usize, end: Option<usize>| {
            let lift = if direction == Direction::B {
                50_000
            } else {
                10_000
            };
            (
                lift + 2 * offset,
                end.filter(|end| end % 7 != 0).map(|end| lift + 3 * end),
            )
        };
        indexed.restate_from(0, &mut restate);
        whole.restate_from(0, &mut restate);
        assert!(
            whole.read(&NoBytes).iter().any(|f| f.wire_end.is_none())
                && whole.read(&NoBytes).iter().any(|f| f.wire_end.is_some()),
            "both kinds of end are restated"
        );
        assert_reads_as_whole(&indexed, &whole, &source);
        assert_eq!(
            indexed.oldest_source_offset(Direction::B, usize::MAX),
            Some(2),
            "still read where it was read"
        );
        let mut census = DroppedFrameCensus::default();
        while !indexed.is_empty() {
            assert!(discard(&mut indexed, &source, &mut census), "a row");
            assert!(discard(&mut whole, &NoBytes, &mut census), "a row");
            assert_reads_as_whole(&indexed, &whole, &source);
        }
        let Store::Indexed(index) = &indexed.rows else {
            panic!("still an index");
        };
        assert!(index.wire_ends.is_empty(), "an empty list keeps no end");
    }

    /// Bodies let go of: what stays readable, what is said of the rest, and what
    /// it costs.
    #[cfg(all(
        feature = "dissect",
        feature = "reassembly",
        feature = "transport-compression"
    ))]
    mod letting_go {
        use super::*;
        use crate::passive::Carried;

        fn number(n: u64) -> Vec<u8> {
            let mut out = Vec::new();
            crate::vle::encode_vle_u64_into(&mut out, n);
            out
        }

        /// A `Push` of `len` bytes on the key `k`.
        fn put(len: usize, seed: usize) -> Vec<u8> {
            let mut out = alloc::vec![0x3D, 0, 1, b'k', 0x01];
            out.extend(number(len as u64));
            out.extend((0..len).map(|k| ((k * 31 + seed * 7) % 251) as u8));
            out
        }

        /// A declaration of the subscriber `id`.
        fn declare(id: u64) -> Vec<u8> {
            crate::lent_control::LentDeclaration::Subscriber {
                id,
                mapping_id: 0,
                suffix: Some("demo/declared"),
            }
            .written_as(crate::policy::DeclareQosExt::Stamped)
            .to_vec()
            .expect("a declaration")
        }

        fn frame_of(sn: u64, records: &[Vec<u8>]) -> Vec<u8> {
            let mut out = alloc::vec![0x25];
            out.extend(number(sn));
            out.extend(records.concat());
            out
        }

        fn fragment(sn: u64, more: bool, piece: &[u8]) -> Vec<u8> {
            let mut out = alloc::vec![if more { 0x66 } else { 0x26 }];
            out.extend(number(sn));
            out.extend_from_slice(piece);
            out
        }

        /// Units of every kind a body is let go of in: a frame of one record and
        /// of two, a message in three pieces with a keep-alive among them, and,
        /// where the door frames units itself, bytes no message decodes from (a
        /// stream ends its framing on them).
        fn units(rounds: usize, door: Door) -> Vec<Vec<u8>> {
            let mut units = Vec::new();
            let mut sn = 0;
            let mut next = || {
                sn += 1;
                sn - 1
            };
            for seed in 0..rounds {
                units.push(frame_of(next(), &[put(900, seed)]));
                let long = put(3_000, seed + 1);
                units.push(fragment(next(), true, &long[..1_000]));
                units.push(fragment(next(), true, &long[1_000..2_000]));
                units.push(alloc::vec![0x04]);
                units.push(fragment(next(), false, &long[2_000..]));
                units.push(frame_of(next(), &[put(200, seed + 2), put(300, seed + 3)]));
                if door == Door::Logged {
                    let mut garbage = alloc::vec![0x1f];
                    garbage.extend((0..400).map(|k| (k % 97) as u8 | 0x80));
                    units.push(garbage);
                }
            }
            units
        }

        /// A source whose stream is gone, and which fills what was let go of with
        /// this byte.
        struct Gone(u8);

        impl UnitBytes for Gone {
            fn stream_bytes(&self, _: Direction, _: usize, _: usize) -> Option<Cow<'_, [u8]>> {
                None
            }

            fn filler(&self) -> u8 {
                self.0
            }
        }

        /// How a list came to hold its units' bytes itself.
        #[derive(Debug, Clone, Copy, PartialEq)]
        enum Door {
            /// Datagrams, logged by copy.
            Logged,
            /// Units of a stream that let go of all of it.
            Streamed,
        }

        /// `units` in one direction, kept through `door`, and the same rows as the
        /// decoded frames they read as.
        fn read(units: &[Vec<u8>], door: Door) -> (MessageList, Vec<PassiveFrame>) {
            let mut list = MessageList::new();
            let mut session = crate::passive::PassiveSession::new();
            let mut keeping = crate::passive::PassiveSession::new();
            let mut kept = Vec::new();
            match door {
                Door::Logged => {
                    for (packet, unit) in units.iter().enumerate() {
                        let present = LinkHandshake::Present;
                        let read =
                            session.next_datagram_unit_on(Direction::A, unit, packet, present);
                        list.push_datagram(read.expect("a unit"), unit, None, present);
                        kept.extend(keeping.next_datagram_on(Direction::A, unit, packet, present));
                    }
                }
                Door::Streamed => {
                    let mut stream = Vec::new();
                    for unit in units {
                        stream.extend_from_slice(&(unit.len() as u16).to_le_bytes());
                        stream.extend_from_slice(unit);
                    }
                    session.push(Direction::A, &stream);
                    keeping.push(Direction::A, &stream);
                    let source = TwoStreams([stream, Vec::new()]);
                    while let Ok(unit) = session.next_unit_with(Direction::A, &|_| None) {
                        list.push_unit(unit, &source);
                    }
                    while let Ok(unit) = keeping.next_unit_with(Direction::A, &|_| None) {
                        kept.extend(unit.frames);
                    }
                    list.keep_before(Direction::A, usize::MAX, &source)
                        .expect("the stream still holds the units");
                }
            }
            assert!(matches!(list.rows, Store::Indexed(_)), "{door:?}: entries");
            assert_eq!(list.len(), kept.len());
            (list, kept)
        }

        /// Every row of `list` read as far as `reach` is the row read whole, but
        /// for the payload it ends in, which says how much of it is not there.
        /// Says how many rows left some of one unread.
        fn assert_fronts(
            list: &MessageList,
            source: &dyn UnitBytes,
            reach: crate::unit_front::Reach,
        ) -> usize {
            fn carried(row: &PassiveFrame) -> &[u8] {
                match (&row.carried, &row.frame) {
                    (Carried::Reassembled { joined, .. }, _) => joined,
                    (_, Ok(InboundFrame::Frame { payload, .. })) => payload,
                    (_, Ok(InboundFrame::Fragment { payload, .. })) => payload,
                    _ => &[],
                }
            }
            fn records(row: &PassiveFrame) -> Option<&crate::network_message::BatchParse> {
                match &row.carried {
                    Carried::Batch(batch) | Carried::Reassembled { batch, .. } => Some(batch),
                    _ => None,
                }
            }
            let rows = list.read(source);
            let fronts = rows.by_front(reach);
            let mut cut = 0;
            for (k, front) in fronts.iter().enumerate() {
                let whole = rows.get(k).expect("reads again");
                let what = alloc::format!("row {k} by {reach:?}");
                assert_eq!(RowHead::of(&front), RowHead::of(&whole), "{what}");
                assert_eq!(front.body, whole.body, "{what}");
                assert!(front.reads_alike(&whole), "{what}: {:?}", *front);
                let produced = list.produced() - list.len() as u64 + k as u64;
                let place = |row: &PassiveFrame| {
                    let fact = list.chain_of(produced, row)?;
                    Some((fact.placed?, fact))
                };
                assert_eq!(place(&front), place(&whole), "{what}");
                let row: &PassiveFrame = &whole;
                if let (Some((placed, _)), Ok(InboundFrame::Fragment { payload, .. })) =
                    (place(row), &row.frame)
                {
                    assert_eq!(placed.length, payload.len() as u64, "{what}");
                }
                let (read, sent) = (carried(&front), carried(&whole));
                assert_eq!(read.len() + front.payload_unread, sent.len(), "{what}");
                assert_eq!(read, &sent[..read.len()], "{what}");
                let (Some(parsed), Some(sent)) = (records(&front), records(&whole)) else {
                    cut += usize::from(front.payload_unread > 0);
                    continue;
                };
                assert_eq!(parsed.spans, sent.spans, "{what}");
                let last = parsed.messages.len() - 1;
                for (at, message) in parsed.messages.iter().enumerate() {
                    let (read, sent) = (payload_of(message), payload_of(&sent.messages[at]));
                    let unread = front.payload_unread_of(at);
                    assert!(
                        unread == 0 || (at == last && read.len() == reach.keep),
                        "{what}"
                    );
                    assert_eq!(read.len() + unread, sent.len(), "{what}, record {at}");
                    assert_eq!(read, &sent[..read.len()], "{what}, record {at}");
                    cut += usize::from(unread > 0);
                    if at == last {
                        assert_last_payload(&rows, k, &whole, sent);
                    }
                }
            }
            cut
        }

        /// The payload `sent` the row at `k` ends in is read where it stands, from
        /// any byte on, unless it was let go of or came in an lz4 batch.
        fn assert_last_payload(rows: &Messages<'_>, k: usize, whole: &PassiveFrame, sent: &[u8]) {
            let found = rows.last_payload(k, sent.len());
            let joined = matches!(whole.carried, Carried::Reassembled { .. });
            if whole.payload_let_go(sent.len()) || (whole.decompressed.is_some() && !joined) {
                assert!(found.and_then(|found| found.whole()).is_none(), "row {k}");
                return;
            }
            let found = found.expect("the payload stands");
            assert_eq!(found.len(), sent.len(), "row {k}");
            assert_eq!(found.whole().expect("reads"), sent, "row {k}");
            for at in (0..sent.len()).step_by(97).chain([sent.len() - 1]) {
                let some = found.from(at).expect("reads");
                assert!(!some.is_empty(), "row {k} from {at}");
                assert_eq!(*some, sent[at..at + some.len()], "row {k} from {at}");
            }
            assert_eq!(found.from(sent.len()).as_deref(), Some(&[][..]));
            assert!(found.from(sent.len() + 1).is_none());
            assert!(rows.last_payload(k, usize::MAX).is_none());
        }

        fn payload_of(message: &crate::network_message::NetworkMessage) -> &[u8] {
            use wz_codecs::push::PushOwnedVariant;
            let crate::network_message::NetworkMessage::Push(push) = message else {
                panic!("a push: {message:?}");
            };
            let PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
                panic!("a put: {push:?}");
            };
            crate::put_payload::inline_bytes(put).expect("bytes in the message")
        }

        /// Wherever the bytes are (the unit in the list, a message in its pieces,
        /// in a copy because a piece's row went, or with its bodies let go), a row
        /// read by its front is the row read whole but for its payload.
        #[test]
        fn a_row_read_by_its_front_differs_in_its_payload_alone() {
            use crate::unit_front::Reach;
            for door in [Door::Logged, Door::Streamed] {
                let units = units(2, door);
                for let_go in [false, true] {
                    let (mut list, kept) = read(&units, door);
                    let mut census = DroppedFrameCensus::default();
                    for step in 0..kept.len() {
                        for (keep, head) in [(0, 2), (0, 40), (7, 16), (100, 300), (64, 4096)] {
                            let cut = assert_fronts(&list, &Gone(0xEE), Reach { keep, head });
                            let expects = head == 40 && step == 0;
                            assert!(cut > 0 || !expects, "{door:?}: nothing was cut");
                        }
                        if let_go {
                            let _ = list.let_go_oldest_body(&Gone(0));
                        } else {
                            assert!(discard(&mut list, &Gone(0), &mut census), "a row");
                        }
                    }
                }
            }
        }

        /// Every row of `list` is `kept`'s from `from` on: the whole of it while
        /// its body is held, and all but the content once it was let go.
        fn assert_rows(list: &MessageList, kept: &[PassiveFrame], source: &dyn UnitBytes) {
            let rows = list.read(source);
            assert_eq!(rows.len(), kept.len());
            for (k, want) in kept.iter().enumerate() {
                let row = rows.try_get(k).expect("reads again").expect("a row");
                assert_eq!(rows.head(k), Some(RowHead::of(want)), "head {k}");
                if row.body.is_let_go() {
                    let shed = want.frame.is_err();
                    assert!(shed || row.reads_alike(want), "row {k}: {:?}", *row);
                } else {
                    assert_eq!(alloc::format!("{:?}", *row), alloc::format!("{want:?}"));
                }
            }
        }

        fn index(list: &MessageList) -> &Index {
            match &list.rows {
                Store::Indexed(index) => index,
                Store::Held(_) => panic!("an index"),
            }
        }

        /// Body by body, oldest first: every row keeps its place, its head and its
        /// structure, the bytes held go down with each, and what went is counted
        /// once, at the row that carried it.
        #[test]
        fn every_row_reads_on_as_its_bodies_go_and_each_is_counted_once() {
            for (door, compressed) in [
                (Door::Logged, false),
                (Door::Streamed, false),
                (Door::Logged, true),
                (Door::Streamed, true),
            ] {
                let units = units(3, door);
                let sent: Vec<Vec<u8>> = if compressed {
                    // The bytes no message decodes from do not open either.
                    units
                        .iter()
                        .filter(|unit| unit[0] != 0x1f)
                        .map(|unit| crate::compression::compress_batch(unit))
                        .collect()
                } else {
                    units.clone()
                };
                let (mut list, kept) = read(&sent, door);
                assert_eq!(
                    list.body_bytes(),
                    sent.iter().map(Vec::len).sum::<usize>(),
                    "{door:?}: each unit's bytes once, and no joined message"
                );
                assert_rows(&list, &kept, &Gone(0));
                let mut went = LetGoBodies::default();
                let mut packets = Vec::new();
                while let Some(packet) = list.oldest_body() {
                    let before = list.body_bytes();
                    packets.push(packet);
                    went.absorb(list.let_go_oldest_body(&Gone(0)));
                    assert!(list.body_bytes() < before, "{door:?}: something went");
                    assert_rows(&list, &kept, &Gone(0xFF));
                }
                assert!(packets.is_sorted(), "{door:?}: oldest first: {packets:?}");
                assert_eq!(list.body_bytes(), 0);
                // Per round: a record of 900, three pieces of 1,000 and one of
                // 200 and 300, and the garbage past its first 64 bytes. The last
                // piece carries the rest of the message's own header.
                let pieces = put(3_000, 0).len() as u64;
                let garbled = door == Door::Logged && !compressed;
                let garbage = if garbled { 401 - 64 } else { 0 };
                let rows = if garbled { 6 } else { 5 };
                assert_eq!(went.bytes, 3 * (900 + pieces + 500 + garbage), "{door:?}");
                assert_eq!(went.bodies, 3 * rows, "{door:?}");

                let rows = list.read(&Gone(0));
                for (k, want) in kept.iter().enumerate() {
                    let row = rows.get(k).expect("a row");
                    let carried_nothing = matches!(want.frame, Ok(InboundFrame::KeepAlive { .. }));
                    assert_eq!(row.body.is_let_go(), !carried_nothing, "{door:?} row {k}");
                    assert_eq!(
                        rows.unit_bytes(k).is_some(),
                        carried_nothing,
                        "{door:?} row {k}: bytes let go are not handed out"
                    );
                    if let Carried::Reassembled { .. } = &want.carried {
                        assert_eq!(row.body, Body::LetGo { bytes: 3_000 });
                    }
                }
                // What stays is rows and skeletons, and none of it a body.
                let left = index(&list);
                assert!(left.kept.is_empty() && left.log.allocated() == 0);
                assert!(left.joins.own.is_empty() && left.joins.pieces.is_empty());
                assert!(left.held.is_empty(), "{door:?}: every unit read on");
            }
        }

        /// A discard after any number of bodies went: the rows left read on, and
        /// an empty list holds nothing.
        #[test]
        fn a_discard_and_a_body_let_go_meet_at_every_point() {
            for door in [Door::Logged, Door::Streamed] {
                let units = units(2, door);
                for bodies in 0..units.len() {
                    let (mut list, kept) = read(&units, door);
                    for _ in 0..bodies {
                        let _ = list.let_go_oldest_body(&Gone(0));
                    }
                    let mut census = DroppedFrameCensus::default();
                    for gone in 1..=kept.len() {
                        assert!(discard(&mut list, &Gone(0), &mut census), "a row");
                        assert_rows(&list, &kept[gone..], &Gone(0));
                    }
                    assert_eq!(census.total(), kept.len());
                    assert_eq!(list.body_bytes(), 0, "{door:?} after {bodies}");
                    let left = index(&list);
                    assert!(left.kept.is_empty() && left.skeletons.is_empty());
                    assert!(left.joins.own.is_empty() && left.joins.skeletons.is_empty());
                    assert!(left.joins.pieces.is_empty() && left.joins.completes.is_empty());
                }
            }
        }

        /// [`units`], and among them the ones letting go turns on: declarations
        /// alone, beside a body and in a message in pieces, the last piece and a
        /// declaration behind other messages of their units.
        fn declaring_units(door: Door) -> Vec<Vec<u8>> {
            let alive = |unit: Vec<u8>| [alloc::vec![0x04, 0x04], unit].concat();
            let long = [declare(3), put(2_000, 4)].concat();
            let mut units = units(1, door);
            units.extend([
                frame_of(20, &[declare(1), put(400, 7)]),
                alive(frame_of(21, &[declare(2)])),
                fragment(22, true, &long[..900]),
                alive(fragment(23, true, &long[900..1_800])),
                alive(fragment(24, false, &long[1_800..])),
                alive(frame_of(25, &[put(100, 8)])),
            ]);
            units
        }

        /// What `list` keeps of its rows, for two lists that let go of them in
        /// different ways.
        fn kept_beside(list: &MessageList) -> alloc::string::String {
            let index = index(list);
            let units = (
                &index.kept,
                &index.skeletons,
                &index.wire_ends,
                &index.spans,
            );
            let rows = (&index.sparse, &index.fates, &index.held, &index.joins);
            let cut = (&index.cut, &index.cut_resync, &index.leavings);
            let bytes = (list.body_bytes(), list.rest_bytes());
            let ended: Vec<EndedChain> = list.ended_chains().collect();
            let chains = (list.chain_prefix(), ended);
            alloc::format!("{units:?} {rows:?} {cut:?} {bytes:?} {chains:?}")
        }

        /// Rows let go of together leave the list what the same rows discarded one
        /// by one leave it, wherever the cuts fall in a unit or in a chain and
        /// whatever became of the bodies before, and hand out the same declarations.
        #[test]
        fn rows_let_go_of_together_leave_what_they_leave_one_by_one() {
            for door in [Door::Logged, Door::Streamed] {
                let units = declaring_units(door);
                let (_, kept) = read(&units, door);
                for bodies in [0, 4, units.len()] {
                    for first in 1..=kept.len() {
                        for then in [1, 5] {
                            let what = alloc::format!("{door:?} {bodies}: {first}, {then}");
                            let (mut together, _) = read(&units, door);
                            let (mut single, _) = read(&units, door);
                            for list in [&mut together, &mut single] {
                                for _ in 0..bodies {
                                    let _ = list.let_go_oldest_body(&Gone(0));
                                }
                            }
                            let mut census = DroppedFrameCensus::default();
                            let mut gone = 0;
                            for rows in [first, then] {
                                let rows = rows.min(kept.len() - gone);
                                let mut said = Vec::new();
                                let mut asked = 0;
                                let went = together.release_while(
                                    &Gone(0),
                                    |head| {
                                        assert_eq!(*head, RowHead::of(&kept[gone + asked]));
                                        asked += 1;
                                        asked <= rows
                                    },
                                    |produced, head, read| {
                                        let read = read.expect("reads again");
                                        said.push((produced, *head, alloc::format!("{read:?}")));
                                    },
                                );
                                assert_eq!(went, rows as u64, "{what}");
                                let mut expected = Vec::new();
                                for _ in 0..rows {
                                    let one = single.discard_oldest(
                                        &Gone(0),
                                        1,
                                        &mut census,
                                        |produced, head, read| {
                                            let read = read.expect("reads again");
                                            expected.push((
                                                produced,
                                                *head,
                                                alloc::format!("{read:?}"),
                                            ));
                                        },
                                    );
                                    assert_eq!(one, 1, "{what}");
                                }
                                if bodies == 0 {
                                    let sent = kept.iter().enumerate().skip(gone).take(rows);
                                    let sent = sent.filter(|(_, row)| row.declares());
                                    let sent = sent.map(|(k, row)| {
                                        (k as u64, RowHead::of(row), alloc::format!("{row:?}"))
                                    });
                                    assert_eq!(expected, sent.collect::<Vec<_>>(), "{what}");
                                }
                                assert_eq!(said, expected, "{what}");
                                gone += rows;
                                assert_eq!(census.total(), gone, "{what}");
                                assert_eq!(kept_beside(&together), kept_beside(&single), "{what}");
                                // One release can give back a list of chunks a second
                                // one halfway leaves twice as long.
                                assert!(logged_allocation(&together) <= logged_allocation(&single));
                                assert_rows(&together, &kept[gone..], &Gone(0));
                            }
                        }
                    }
                }
            }
        }

        /// A stream that counts the units read from it.
        struct Counted {
            stream: TwoStreams,
            reads: core::cell::Cell<usize>,
        }

        impl UnitBytes for Counted {
            fn stream_bytes(
                &self,
                direction: Direction,
                from: usize,
                to: usize,
            ) -> Option<Cow<'_, [u8]>> {
                self.reads.set(self.reads.get() + 1);
                self.stream.stream_bytes(direction, from, to)
            }
        }

        /// `units` in a list that reads them from a stream, and the stream.
        fn read_in_place(units: &[Vec<u8>]) -> (MessageList, Counted) {
            let mut list = MessageList::new();
            let mut session = crate::passive::PassiveSession::new();
            let framed = units.iter().map(|unit| {
                let len = (unit.len() as u16).to_le_bytes();
                [&len[..], unit].concat()
            });
            let stream: Vec<u8> = framed.collect::<Vec<_>>().concat();
            session.push(Direction::A, &stream);
            let source = Counted {
                stream: TwoStreams([stream, Vec::new()]),
                reads: core::cell::Cell::new(0),
            };
            while let Ok(unit) = session.next_unit_with(Direction::A, &|_| None) {
                list.push_unit(unit, &source);
            }
            source.reads.set(0);
            (list, source)
        }

        /// Letting go of rows reads a unit again for a declaration in it or for a
        /// piece of a message, once whatever the number of its rows, and reads no
        /// other: not the pieces of a message that declared nothing, and not one
        /// row of a capture of bodies. A list that discards its rows one at a time
        /// reads as many, and counts what it keeps of a unit for the rows after.
        #[test]
        fn letting_go_reads_a_unit_for_what_it_leaves_and_once() {
            let alive = |unit: Vec<u8>| [alloc::vec![0x04; 5], unit].concat();
            let bodies = |sn: u64| alive(frame_of(sn, &[put(300, 1)]));
            let declaration = |sn: u64| alive(frame_of(sn, &[declare(sn), declare(sn + 1)]));
            let several = |sn: u64| {
                let one = |k: u64| alive(frame_of(3 * sn + k, &[declare(k)]));
                [one(0), one(1), one(2)].concat()
            };
            let long = put(3_000, 2);
            let piece = |sn: u64, at: usize| fragment(sn, at < 2, &long[at * 1_000..][..1_000]);
            let units = |of: &dyn Fn(u64) -> Vec<u8>| (0..90).map(of).collect::<Vec<_>>();
            for (name, units, expected, declared) in [
                ("bodies", units(&bodies), 0, 0),
                ("declarations", units(&declaration), 90, 90),
                ("several to a unit", units(&several), 90, 270),
                ("pieces", units(&|sn| piece(sn, sn as usize % 3)), 90, 0),
            ] {
                let (mut list, source) = read_in_place(&units);
                let rows = list.len() as u64;
                let mut said = 0;
                let went = list.release_while(
                    &source,
                    |_| true,
                    |_, _, read| {
                        assert!(read.is_ok(), "{name}");
                        said += 1;
                    },
                );
                assert_eq!(went, rows, "{name}");
                assert_eq!(source.reads.get(), expected, "{name}: {rows} rows");
                assert_eq!(said, declared, "{name}");
                assert!(list.is_empty(), "{name}");
                // The first piece of a message still held is read for the message
                // too, which is held as a copy from then on.
                if name == "pieces" {
                    continue;
                }
                let (mut list, source) = read_in_place(&units);
                let (mut said, mut most) = (0, 0);
                let mut census = DroppedFrameCensus::default();
                while !list.is_empty() {
                    let one = list.discard_oldest(&source, 1, &mut census, |_, _, read| {
                        assert!(read.is_ok(), "{name}");
                        said += 1;
                    });
                    assert_eq!(one, 1, "{name}");
                    let kept = index(&list).leavings.as_ref().map_or(0, |kept| {
                        let rows = kept.rows.as_ref().expect("read again");
                        let heap = rows.iter().map(|(_, row)| Leavings::heap_of(row));
                        crate::heap_account::vec_deque_bytes(rows) + heap.sum::<usize>()
                    });
                    assert_eq!(list.rest_bytes(), kept, "{name}");
                    assert!(list.memory().small >= kept, "{name}");
                    most = most.max(kept);
                }
                assert_eq!(source.reads.get(), expected, "{name}: one at a time");
                assert_eq!((said, census.total()), (declared, rows as usize), "{name}");
                assert_eq!(most > 0, name == "several to a unit", "{name}: {most}");
                assert_eq!(list.rest_bytes(), 0, "{name}");
            }
        }

        /// A row that cannot be read again and declared something says so; one that
        /// declared nothing has nothing to say, and goes like any other.
        #[test]
        fn only_a_declaration_that_cannot_be_read_again_is_said_to_be_unread() {
            let units = [
                frame_of(0, &[put(300, 1)]),
                [alloc::vec![0x04], frame_of(1, &[declare(1)])].concat(),
                fragment(2, true, &put(900, 2)[..500]),
                frame_of(3, &[declare(2), put(300, 3)]),
            ];
            let (mut list, _) = read_in_place(&units);
            let mut unread = Vec::new();
            let went = list.release_while(
                &Gone(0),
                |_| true,
                |produced, _, read| {
                    assert!(matches!(read, Err(ReadAgainRefused::StreamGone { .. })));
                    unread.push(produced);
                },
            );
            assert_eq!((went, unread), (5, alloc::vec![2, 4]));
            assert!(list.is_empty());

            // A bound that takes them counts by its kind each it had no need to read.
            let (mut list, _) = read_in_place(&units);
            let mut census = DroppedFrameCensus::default();
            let mut unread = Vec::new();
            let went = list.discard_oldest(&Gone(0), 9, &mut census, |produced, _, read| {
                assert!(read.is_err());
                unread.push(produced);
            });
            assert_eq!((went, unread), (5, alloc::vec![2, 4]));
            assert_eq!((census.frame(), census.keep_alive()), (1, 1));
            assert_eq!((census.unread(), census.total()), (3, 5));
        }

        /// A discard takes the first piece of a message still held: the message is
        /// held as a copy from then on, counted, and goes like another body.
        #[test]
        fn a_message_outlives_the_row_of_its_first_piece() {
            let units = units(1, Door::Logged);
            let (mut list, kept) = read(&units, Door::Logged);
            let mut census = DroppedFrameCensus::default();
            assert!(discard(&mut list, &Gone(0), &mut census), "the frame");
            let before = list.body_bytes();
            assert!(discard(&mut list, &Gone(0), &mut census), "the first piece");
            let message = put(3_000, 1).len();
            let piece = units[1].len();
            assert_eq!(list.body_bytes(), before - piece + message);
            assert_eq!(index(&list).joins.own.len(), 1);
            assert_rows(&list, &kept[2..], &Gone(0));
            while list.oldest_body().is_some() {
                let _ = list.let_go_oldest_body(&Gone(0));
                assert_rows(&list, &kept[2..], &Gone(0));
            }
            assert_eq!(list.body_bytes(), 0);
            assert_eq!(census.total(), 2);
        }

        /// A message whose first piece was let go before its last arrived reads
        /// whole: its rows can no longer say it, so the list holds it.
        #[test]
        fn a_message_completed_after_a_piece_went_is_read_whole() {
            let message = put(3_000, 9);
            let pieces = [
                fragment(0, true, &message[..1_500]),
                fragment(1, false, &message[1_500..]),
            ];
            let mut session = crate::passive::PassiveSession::new();
            let mut list = MessageList::new();
            for (packet, unit) in pieces.iter().enumerate() {
                let present = LinkHandshake::Present;
                let read = session.next_datagram_unit_on(Direction::A, unit, packet, present);
                list.push_datagram(read.expect("a unit"), unit, None, present);
                if packet == 0 {
                    assert!(list.let_go_oldest_body(&Gone(0)).bodies == 1);
                }
            }
            assert_eq!(list.body_bytes(), pieces[1].len() + message.len());
            let rows = list.read(&Gone(0));
            assert!(rows.get(0).expect("a row").body.is_let_go());
            let last = rows.get(1).expect("a row");
            assert_eq!(last.body, Body::Held);
            assert!(
                matches!(&last.carried, Carried::Reassembled { joined, .. } if *joined == message)
            );
        }

        /// A row no entry can stand for is held as its decoded frame, counted, and
        /// let go of with the bytes of its unit.
        #[test]
        fn a_row_kept_whole_lets_its_body_go_too() {
            let mut session = crate::passive::PassiveSession::new();
            let mut list = MessageList::new();
            for (packet, unit) in units(1, Door::Logged).iter().enumerate() {
                let present = LinkHandshake::Present;
                let mut read = session
                    .next_datagram_unit_on(Direction::A, unit, packet, present)
                    .expect("a unit");
                refuse(&mut read.frames);
                list.push_datagram(read, unit, None, present);
            }
            let sent: usize = units(1, Door::Logged).iter().map(Vec::len).sum();
            assert!(list.body_bytes() > sent, "the bytes and the frames");
            let rows = list.len();
            while list.oldest_body().is_some() {
                let before = list.body_bytes();
                let _ = list.let_go_oldest_body(&NoBytes);
                assert!(list.body_bytes() < before);
            }
            assert_eq!(list.body_bytes(), 0);
            assert!(list.whole_units.is_empty() && list.whole_bodies.is_empty());
            assert_eq!(list.len(), rows, "and no row went");
            let read = list.read(&NoBytes);
            for k in 0..rows {
                let row = read.get(k).expect("a row");
                let read: &PassiveFrame = &row;
                let carried_nothing = matches!(read.frame, Ok(InboundFrame::KeepAlive { .. }));
                assert_eq!(row.body.is_let_go(), !carried_nothing, "row {k}");
                assert_eq!(row.body_heap(), 0, "row {k}");
            }
        }

        /// What the list says it holds beside bodies is what its structures hold,
        /// at every step of the bodies going and then of the rows, and it is none
        /// once they are gone.
        #[test]
        fn what_stays_of_a_row_is_counted_until_the_row_goes() {
            let recount = |list: &MessageList| match &list.rows {
                Store::Held(log) => {
                    let held = log.iter_from(0).map(PassiveFrame::declared_heap);
                    held.sum::<usize>()
                }
                Store::Indexed(index) => {
                    let cut = |cut: &SortedChunks<u64, Skeleton>| {
                        cut.values().map(Skeleton::allocated_bytes).sum::<usize>()
                    };
                    let held = index.held.values().map(PassiveFrame::declared_heap);
                    cut(&index.skeletons) + cut(&index.joins.skeletons) + held.sum::<usize>()
                }
            };
            for refused in [false, true] {
                let mut session = crate::passive::PassiveSession::new();
                let mut list = MessageList::new();
                let mut sent = units(2, Door::Logged);
                sent.insert(0, frame_of(90, &[declare(1), put(400, 7), declare(2)]));
                sent.push(frame_of(91, &[declare(3)]));
                for (packet, unit) in sent.iter().enumerate() {
                    let present = LinkHandshake::Present;
                    let mut read = session
                        .next_datagram_unit_on(Direction::A, unit, packet, present)
                        .expect("a unit");
                    if refused {
                        refuse(&mut read.frames);
                    }
                    list.push_datagram(read, unit, None, present);
                    assert_eq!(list.rest_bytes(), recount(&list), "refused {refused}");
                }
                while list.oldest_body().is_some() {
                    let _ = list.let_go_oldest_body(&NoBytes);
                    assert_eq!(list.rest_bytes(), recount(&list), "refused {refused}");
                }
                assert_eq!(list.body_bytes(), 0);
                let declared = |k: usize| {
                    let row = list.read(&NoBytes).get(k).expect("a row");
                    match &row.carried {
                        Carried::Batch(batch) => {
                            let names = batch.messages.iter().map(|message| message.name());
                            names.filter(|name| *name == "Declare").count()
                        }
                        _ => 0,
                    }
                };
                assert_eq!(declared(0), 2, "refused {refused}");
                assert_eq!(declared(list.len() - 1), 1, "refused {refused}");
                assert!(list.rest_bytes() > 0, "refused {refused}");
                while discard(&mut list, &NoBytes, &mut DroppedFrameCensus::default()) {
                    assert_eq!(list.rest_bytes(), recount(&list), "refused {refused}");
                }
                assert_eq!(list.rest_bytes(), 0, "refused {refused}");
            }
        }

        /// A list held under a ceiling as it grows looks at each entry a fixed
        /// number of times, however many it holds.
        #[test]
        fn holding_a_ceiling_looks_at_each_row_a_fixed_number_of_times() {
            for rounds in [40, 400] {
                let mut session = crate::passive::PassiveSession::new();
                let mut list = MessageList::new();
                for (packet, unit) in units(rounds, Door::Logged).iter().enumerate() {
                    let present = LinkHandshake::Present;
                    let read = session.next_datagram_unit_on(Direction::A, unit, packet, present);
                    list.push_datagram(read.expect("a unit"), unit, None, present);
                    while list.body_bytes() > 10_000 {
                        let _ = list.let_go_oldest_body(&Gone(0));
                    }
                }
                let (walked, rows) = (index(&list).walked, list.len() as u64);
                assert!(
                    walked <= 4 * rows,
                    "{walked} looks at {rows} rows, which must not grow with the rows held"
                );
            }
        }
    }

    /// The row a list keeps for every message it can read again, whatever its
    /// unit. A word more and every list of a capture grows by it.
    #[test]
    fn an_entry_is_forty_eight_bytes() {
        assert_eq!(core::mem::size_of::<UnitRow>(), 48);
    }

    /// A row held in the entry log reads back as it went in, whatever it holds
    /// (open-debt item 924, D10): every field at its largest, at zero, a row kept
    /// whole between them, a row turned whole in place, a row rewritten to a value
    /// below the chunk's first.
    #[test]
    fn rows_come_back_from_the_column_log_as_they_went_in() {
        let largest = UnitRow {
            anchor: u64::MAX,
            locator: u64::MAX,
            observed_at_ns: u64::MAX,
            unit_len: u32::MAX,
            wire_len: u32::MAX,
            unit_offset: u32::MAX,
            batch_index: u32::MAX,
            context: u32::MAX,
            prefix_width: u8::MAX,
            kind: u8::MAX,
            flags: !HELD,
        };
        let plain = |k: u64| UnitRow {
            anchor: 1_000 + 70 * k,
            locator: 1_002 + 70 * k,
            observed_at_ns: 1_700_000_000_000_000_000 + 25_000 * k,
            unit_len: 64,
            wire_len: 64,
            unit_offset: (k % 3) as u32,
            batch_index: (k % 3) as u32,
            context: (k / 500) as u32,
            prefix_width: 2,
            kind: 7,
            flags: (if k % 2 == 1 { SIDE_B } else { 0 }) | TIMED,
        };
        let mut rows = UnitRows::default();
        let mut expected: Vec<UnitRow> = Vec::new();
        for k in 0..3_000u64 {
            let row = if k == 1_500 { largest } else { plain(k) };
            rows.push_back(row);
            expected.push(row);
            if k % 1_000 == 999 {
                rows.push_held();
                expected.push(UnitRow::HELD_ROW);
            }
        }
        assert_eq!(rows.len(), expected.len());
        for (at, want) in expected.iter().enumerate() {
            let got = rows.get(at).expect("a row");
            if want.flags & HELD != 0 {
                assert!(matches!(got.entry(), Entry::Held), "row {at} is kept whole");
            } else {
                assert_eq!(got.columns(), want.columns(), "row {at}");
            }
        }
        // A row turned whole in place, and one rewritten below the chunk's first.
        rows.hold(5);
        assert!(matches!(rows.get(5).expect("a row").entry(), Entry::Held));
        let mut moved = plain(6);
        moved.anchor = 3;
        assert!(rows.set(6, moved));
        assert_eq!(rows.get(6).expect("a row").columns(), moved.columns());
        assert_eq!(rows.get(7).expect("a row").columns(), plain(7).columns());
        assert_eq!(
            rows.iter_from(2_999).count(),
            expected.len() - 2_999,
            "the iterator reaches the end"
        );
        rows.release(2_999);
        assert_eq!(rows.len(), expected.len() - 2_999);
        assert_eq!(
            rows.get(0).expect("a row").columns(),
            expected[2_999].columns()
        );
        rows.release(expected.len());
        assert_eq!(rows.len(), 0);
    }

    /// EVERY ROUTER OUTCOME SURVIVES THE CODE A CHAIN ROW KEEPS IT AS, and no two
    /// share one. The matches below have no wildcard, so a reason added to the
    /// router does not compile until it is listed here.
    #[cfg(feature = "reassembly")]
    #[test]
    fn every_router_outcome_survives_its_code() {
        use crate::reassembly_dispatch::{AbortReason as A, RefuseReason as R};
        let aborts = [
            A::OutOfOrder,
            A::CapacityOverflow,
            A::SenderDropped,
            A::Superseded,
            A::Unresolvable,
        ];
        let refusals = [R::PeerQuota, R::PoolExhausted, R::MissingStartMarker];
        for why in aborts {
            match why {
                A::OutOfOrder
                | A::CapacityOverflow
                | A::SenderDropped
                | A::Superseded
                | A::Unresolvable => {}
            }
        }
        for why in refusals {
            match why {
                R::PeerQuota | R::PoolExhausted | R::MissingStartMarker => {}
            }
        }
        let mut every = alloc::vec![
            IngestOutcome::Begun,
            IngestOutcome::Continued,
            IngestOutcome::Reassembled,
        ];
        every.extend(aborts.map(IngestOutcome::Aborted));
        every.extend(refusals.map(IngestOutcome::Refused));
        let mut codes: Vec<u64> = Vec::new();
        for outcome in every {
            let code = outcome_code(outcome);
            assert_eq!(code & !OUTCOME_BITS, 0, "{outcome:?} fits its bits");
            assert_eq!(outcome_of_code(code), Some(outcome));
            assert!(!codes.contains(&code), "{outcome:?} has a code of its own");
            codes.push(code);
        }
    }

    /// A CHAIN ROW READS BACK WHAT THE FOLD MADE OF IT, by produced-index, with
    /// two conduits' chains interleaved (an identity below the row before's) and
    /// an offset past four bytes, and a release takes the rows before it.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_chain_row_reads_back_what_the_fold_made_of_it() {
        use crate::reassembly_dispatch::{AbortReason, RefuseReason};
        let fact =
            |outcome: IngestOutcome, chain_id: Option<u64>, placed: Option<(u32, u64)>| ChainFact {
                outcome,
                chain_id,
                sn: 0,
                placed: placed.map(|(index, offset)| Placed {
                    index,
                    offset,
                    length: 0,
                }),
                held_at_abort: None,
            };
        let far = u64::from(u32::MAX) + 7;
        let kept = [
            (0, 1, fact(IngestOutcome::Begun, Some(0), Some((0, 0)))),
            (2, 2, fact(IngestOutcome::Begun, Some(1), Some((0, 0)))),
            (3, 3, fact(IngestOutcome::Begun, Some(2), Some((0, 0)))),
            (
                4,
                3,
                fact(IngestOutcome::Continued, Some(1), Some((1, 300))),
            ),
            (5, 3, fact(IngestOutcome::Continued, None, None)),
            (
                6,
                3,
                fact(
                    IngestOutcome::Aborted(AbortReason::OutOfOrder),
                    Some(0),
                    None,
                ),
            ),
            (
                9,
                3,
                fact(
                    IngestOutcome::Refused(RefuseReason::MissingStartMarker),
                    None,
                    None,
                ),
            ),
            (
                10,
                3,
                fact(IngestOutcome::Reassembled, Some(2), Some((1, far))),
            ),
        ];
        let mut rows = ChainRows::default();
        for (produced, minted, fact) in &kept {
            rows.push(*produced, *minted, fact);
        }
        for (produced, _, fact) in &kept {
            let got = rows.get(*produced).expect("a row the fold moved");
            assert_eq!(got.outcome, fact.outcome, "row {produced}");
            assert_eq!(got.chain_id, fact.chain_id, "row {produced}");
            assert_eq!(
                got.placed,
                fact.placed.map(|p| (p.index, p.offset)),
                "row {produced}"
            );
        }
        assert!(rows.get(1).is_none(), "a row the fold did not move");
        assert!(rows.get(11).is_none(), "a row past the last");
        rows.release_before(5);
        assert!(rows.get(4).is_none());
        assert!(rows.get(5).is_some());
        rows.release_before(11);
        assert!(rows.get(10).is_none());
    }

    /// AN ENDED CHAIN READS BACK AS IT WAS KEPT, every ending, both directions and
    /// channels, a head with and without a key and a suffix; the row that aborted
    /// a chain reads what it had staged off it, and a release takes a chain with
    /// its suffix.
    #[cfg(all(feature = "reassembly", feature = "dissect"))]
    #[test]
    fn an_ended_chain_reads_back_as_it_was_kept() {
        use crate::dissect::{BatchHead, HeadKeyexpr, MessageName};
        use crate::qos::Priority;
        use crate::reassembly_dispatch::AbortReason;
        let chain = |chain_id: u64,
                     key: ChainKey,
                     ending: ChainEnding,
                     fragments: u32,
                     last_sn: Option<u64>,
                     head: Option<BatchHead>| EndedChain {
            chain_id,
            key,
            ending,
            fragments,
            bytes: u64::from(fragments) * 40,
            first_sn: Some(chain_id * 2),
            last_sn,
            starts_at_message: head.is_some(),
            head,
        };
        let kept = [
            (
                1,
                chain(
                    0,
                    (Direction::A, true, Priority::Data),
                    ChainEnding::Aborted(AbortReason::Unresolvable),
                    2,
                    Some(1),
                    Some(BatchHead {
                        message: Some(MessageName::Push),
                        keyexpr: Some(HeadKeyexpr {
                            id: 5,
                            mapping: 1,
                            suffix: Some("chain/joined".into()),
                        }),
                    }),
                ),
            ),
            (
                1,
                chain(
                    3,
                    (Direction::B, false, Priority::Background),
                    ChainEnding::Superseded,
                    0,
                    None,
                    None,
                ),
            ),
            (
                4,
                chain(
                    2,
                    (Direction::B, true, Priority::Control),
                    ChainEnding::Expired,
                    1,
                    Some(9),
                    Some(BatchHead {
                        message: None,
                        keyexpr: None,
                    }),
                ),
            ),
            (
                4,
                chain(
                    1,
                    (Direction::A, false, Priority::RealTime),
                    ChainEnding::Aborted(AbortReason::OutOfOrder),
                    0,
                    None,
                    None,
                ),
            ),
            (
                7,
                chain(
                    6,
                    (Direction::A, true, Priority::DataLow),
                    ChainEnding::AbandonedAtEnd,
                    3,
                    Some(u64::MAX),
                    Some(BatchHead {
                        message: Some(MessageName::Request),
                        keyexpr: Some(HeadKeyexpr {
                            id: 0,
                            mapping: 0,
                            suffix: None,
                        }),
                    }),
                ),
            ),
        ];
        let mut ended = EndedChains::default();
        for (rows_end, chain) in &kept {
            ended.push(*rows_end, chain.clone());
        }
        let read: Vec<EndedChain> = ended.iter().collect();
        let want: Vec<EndedChain> = kept.iter().map(|(_, chain)| chain.clone()).collect();
        assert_eq!(read, want);
        assert_eq!(
            ended.held_at_abort(1, 0),
            Some(ChainSoFar {
                fragments: 2,
                bytes: 80,
                last_sn: 1,
            })
        );
        assert_eq!(
            ended.held_at_abort(4, 1),
            None,
            "a chain that staged nothing held nothing"
        );
        assert_eq!(ended.held_at_abort(4, 2), None, "an expiry is no abort");
        assert_eq!(ended.held_at_abort(4, 0), None, "chain 0 ended below 1");
        ended.release_before(1);
        assert_eq!(ended.iter().count(), 3);
        assert!(ended.suffixes.is_empty(), "a chain's suffix goes with it");
        ended.release_before(7);
        assert_eq!(ended.iter().count(), 0);
    }

    /// The earliest instant a list holds, by walking every row it holds.
    fn walked_oldest(list: &MessageList, source: &dyn UnitBytes) -> Option<u64> {
        list.read(source)
            .iter()
            .filter_map(|row| row.observed_at_ns)
            .min()
    }

    /// The instants a list's rows are given: a clock that moves forward, stands
    /// still, steps back past rows still held, and is absent.
    const CLOCK: [Option<u64>; 12] = [
        Some(5_000),
        Some(6_000),
        Some(6_000),
        None,
        Some(9_000),
        Some(4_000),
        Some(7_000),
        None,
        Some(3_000),
        Some(8_000),
        Some(8_500),
        Some(2_000),
    ];

    fn timed(frame: &mut PassiveFrame, at: Option<u64>) {
        frame.observed_at_ns = at;
        frame.observed_at_ms = at.map(|ns| ns / crate::passive::NANOS_PER_MILLI);
    }

    /// A list that keeps its rows whole names the earliest instant it holds
    /// after every append and every discard, the head of the list or not.
    #[test]
    fn a_list_kept_whole_keeps_its_earliest_instant_as_rows_come_and_go() {
        let mut list = MessageList::new();
        let mut census = DroppedFrameCensus::default();
        assert_eq!(list.oldest_observed_ns(), None, "nothing held");
        for (k, at) in CLOCK.iter().cycle().take(5 * CLOCK.len()).enumerate() {
            let mut row = frame();
            timed(&mut row, *at);
            list.push(row);
            if k % 3 == 2 {
                assert!(discard(&mut list, &NoBytes, &mut census), "a row");
            }
            assert_eq!(
                list.oldest_observed_ns(),
                walked_oldest(&list, &NoBytes),
                "after row {k}"
            );
        }
        while !list.is_empty() {
            assert!(discard(&mut list, &NoBytes, &mut census), "a row");
            assert_eq!(list.oldest_observed_ns(), walked_oldest(&list, &NoBytes));
        }
        assert_eq!(list.oldest_observed_ns(), None, "nothing held again");
    }

    /// A list that keeps its rows as index entries reads the instants off their
    /// heads, and keeps the same answer as a walk of its rows through appends of
    /// whole units and discards that cut a unit.
    #[test]
    fn a_list_of_entries_keeps_its_earliest_instant_as_rows_come_and_go() {
        let units = datagrams(4 * CLOCK.len());
        let mut session = crate::passive::PassiveSession::new();
        let mut list = MessageList::new();
        let mut census = DroppedFrameCensus::default();
        for (packet, unit) in units.iter().enumerate() {
            let Some(mut read) =
                session.next_datagram_unit_on(Direction::A, unit, packet, LinkHandshake::Present)
            else {
                continue;
            };
            for frame in &mut read.frames {
                timed(frame, CLOCK[packet % CLOCK.len()]);
            }
            list.push_datagram(read, unit, None, LinkHandshake::Present);
            if packet % 2 == 1 {
                assert!(discard(&mut list, &NoBytes, &mut census), "a row");
            }
            assert_eq!(
                list.oldest_observed_ns(),
                walked_oldest(&list, &NoBytes),
                "after packet {packet}"
            );
        }
        assert!(
            matches!(list.rows, Store::Indexed(_)),
            "the units became entries, or this read nothing but whole rows"
        );
        while !list.is_empty() {
            assert!(discard(&mut list, &NoBytes, &mut census), "a row");
            assert_eq!(list.oldest_observed_ns(), walked_oldest(&list, &NoBytes));
        }
    }
}
