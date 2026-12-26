// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2102 (open-debt item 524) — the LIVE half of the dissection ABI: a handle
//! that keeps a dissection alive across calls, is fed packet by packet, and
//! hands decoded messages back as FIXED-LAYOUT BINARY RECORDS.
//!
//! # The gap this closes
//!
//! Every other door in this library takes a whole capture and returns a JSON
//! document. That is the right shape for a file — it ends, so one call can read
//! all of it — and it is the wrong shape for a link, which does not. A consumer
//! watching a running system had two options and neither is a live tap: hand
//! the same growing buffer in again and pay a full re-dissection per call, or
//! cut the stream into windows and lose every message that straddles a cut.
//!
//! Nothing was missing from the engine. `wz_capture::Dissection` has been fed
//! packet at a time since R311y594 (`push_packet_at`), and
//! `DissectionLimits::for_live_tap` is the configuration that makes an endless
//! feed safe. What was missing is the door.
//!
//! # Why the records are BINARY, alone among this ABI's outputs
//!
//! The crate doc argues at length for handing back a self-describing document
//! rather than a struct tree, and that argument is about SHAPE STABILITY: a
//! walker added to the field tree must not be an ABI break. It does not reach
//! here, because these records carry no walker output. They are the handful of
//! scalars that say a message arrived — when, on which flow, which way, how
//! long, what kind — and that set is the transport's, not the dissector's.
//!
//! What does reach here is cost. A live tap renders per message, at line rate;
//! serialising each one to JSON and parsing it back is work proportional to the
//! traffic, paid twice, for facts that are eight fixed fields. A consumer that
//! wants the field tree of one message still asks for it by name
//! ([`crate::wz_dissect_transport_message`]) and pays for that one.
//!
//! # The identity problem this module is really about
//!
//! Draining incrementally means remembering what has already been taken, and
//! the naive bookmark — an index into a flow's message list — is WRONG here in
//! a way that is silent. A bounded dissection trims from the FRONT
//! (`MessageList::discard_oldest`) and evicts whole flows, so an index means
//! something different after every trim.
//!
//! Two facts fix it, and both were added for this:
//!
//! * `MessageList::produced` — messages EVER appended to a list, which no trim
//!   moves. A watermark stated against it survives everything a bound does.
//! * `wz_capture::MessageListOrigin` — which list, said in the wire's own terms
//!   rather than by position, so a name survives a flow being evicted from the
//!   middle of its table or a QUIC stream being appended to its.
//!
//! With those, `produced - len` is the produced-index of the oldest message
//! still held, and a watermark below it is EXACTLY the count that was discarded
//! before this consumer reached it. That number is reported
//! ([`LiveDissection::lost`]) rather than swallowed, on this workspace's
//! standing rule: a bound that takes something away and does not say so reports
//! a floor as a total.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use wz_capture::link::FlowKey;
use wz_capture::messages::RowHead;
use wz_capture::{
    AnchorSpace, CaptureCursor, CaptureError, Dissection, DissectionLimits, FollowError,
    LentCapture, MessageListOrigin, ScoutingDatagram,
};
use wz_session_core::passive::Direction;

/// THE CALLBACK A CALLER SET FOR LONG CALLS: asked how far a census or a field
/// document has got, and able to stop it. See [`LiveDissection::set_progress`].
///
/// `callback(user, done, total)` returns non-zero to go on and zero to stop. It is
/// called on the thread that made the call, between steps of the work, and `user`
/// is handed back untouched; this library never reads through it.
#[derive(Clone, Copy)]
pub struct ProgressHook {
    callback: unsafe extern "C" fn(*mut core::ffi::c_void, u64, u64) -> core::ffi::c_int,
    user: *mut core::ffi::c_void,
}

// SAFETY: the hook holds a function pointer and an address the CALLER owns and
// never dereferences. Whether calling the one with the other is sound from a thread
// is the caller's contract, stated on the setter: it is called on the thread of the
// call that is running, and a handle shared between threads is the caller's to
// keep to one call at a time if its callback is not thread-safe.
unsafe impl Send for ProgressHook {}
// SAFETY: as above; the hook is copied, not shared mutably.
unsafe impl Sync for ProgressHook {}

impl ProgressHook {
    /// A hook that asks `callback`, handing it `user` each time.
    pub fn new(
        callback: unsafe extern "C" fn(*mut core::ffi::c_void, u64, u64) -> core::ffi::c_int,
        user: *mut core::ffi::c_void,
    ) -> Self {
        Self { callback, user }
    }

    /// Ask: `true` to go on, `false` to stop.
    fn ask(&self, done: u64, total: u64) -> bool {
        // SAFETY: the caller of the setter promised `callback` may be called with
        // `user` for as long as the hook is set.
        unsafe { (self.callback)(self.user, done, total) != 0 }
    }
}

/// Ask the hook how a long call is going: `true` to go on. No hook asks nothing and
/// goes on. A `match` and not `map_or`/`is_none_or`, because the first is what
/// clippy refuses and the second is newer than this crate's MSRV.
fn asked(hook: Option<ProgressHook>, done: u64, total: u64) -> bool {
    match hook {
        Some(h) => h.ask(done, total),
        None => true,
    }
}

/// The `origin` a SCOUTING record carries.
///
/// Not a `MessageListOrigin` code, because the scouting list is not one of that
/// enumeration's lists: it is a flow's pre-session list, walked by nothing that
/// walks `Dissection::message_lists_with_origin`, and adding it there would
/// hand Scout and Hello to every census plane that folds transport messages.
/// So this door names it itself, as the next number after the five that
/// [`origin_code`] assigns.
pub const ORIGIN_SCOUTING: u8 = 6;

/// R2102 — a message this reader could not decode. Not a variant of
/// `InboundFrame` at all — the failure lives in the `Result` around it — so its
/// code is assigned here, at the one place that holds both halves.
pub const KIND_UNDECODABLE: u8 = 0;

/// The frame's own header declared a length past what the session's InitAck
/// agreed to. A protocol violation by the sender; the message still decoded.
pub const FLAG_EXCEEDS_NEGOTIATED_BATCH: u32 = 1 << 0;
/// This message cannot occur on the link that carried it, so it was reported
/// and NOT folded into the session context.
pub const FLAG_INADMISSIBLE_ON_LINK: u32 = 1 << 1;
/// The first message after the reader recovered its framing. Everything between
/// the loss and here was skipped.
pub const FLAG_AFTER_RESYNC: u32 = 1 << 2;

/// The sentinel a record carries when the caller supplied no clock reading.
///
/// Not zero: zero is a legal instant, and a live tap whose clock genuinely
/// starts at zero must not be reported as having no clock at all.
pub const NO_TIMESTAMP: u64 = u64::MAX;

/// R2102 (open-debt item 524) — ONE decoded transport message, as the bytes a C
/// consumer receives.
///
/// 56 bytes, 8-aligned. `#[repr(C)]` with explicitly sized fields and the
/// widest first, so the
/// layout is the one the header declares on every ABI this library is built
/// for. Its size is pinned on both sides of the boundary — see
/// `the_record_layout_is_the_one_the_header_declares` here and the matching
/// `sizeof` assertion in `tests/c_abi_consumer.c`.
///
/// The name carries a VERSION and that is the whole compatibility story for
/// this type: field names are read from a header, not by name at runtime, so a
/// layout change is a new struct and a new door rather than a silently
/// different meaning for the same one.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WzDissectRecord {
    /// When this message was CAPTURED, in nanoseconds: the instant of the packet
    /// that carried its first byte, or [`NO_TIMESTAMP`] if no clock was ever
    /// set.
    ///
    /// Two things a consumer has to know, and they look alike:
    ///
    /// * it is the capture's own time for the message, to the nanosecond that
    ///   was pushed, and NOT the clock as of the moment this reader decoded it:
    ///   a message decoded from bytes that waited behind a hole carries its own
    ///   packet's instant and not the instant the capture ended. It was that
    ///   decoding-time clock truncated to the millisecond until field-document
    ///   revision 31, and a consumer that divides by a million sees what it
    ///   always saw;
    /// * a push carrying [`NO_TIMESTAMP`] leaves the clock WHERE IT STOOD, so a
    ///   record can carry the instant of an earlier packet. That is a different
    ///   fact from having no clock at all, and only the second reports the
    ///   sentinel — see
    ///   `a_clock_that_never_moved_is_told_apart_from_one_that_stopped`.
    pub ts_ns: u64,
    /// The CONVERSATION: a number this handle assigns each flow it sees,
    /// counting from zero in order of first appearance. Stable for the life of
    /// the handle and meaningless outside it.
    ///
    /// Everything one UDP conversation carries shares this — the cleartext
    /// messages and whatever was recovered from inside QUIC alike — because
    /// that is what a reader grouping by "connection" means.
    pub flow_id: u64,
    /// The COORDINATE SPACE: a number per message LIST, on the same counter.
    ///
    /// # Why this is not [`Self::flow_id`]
    ///
    /// Two records' anchors are comparable exactly when this matches. A flow
    /// can carry several lists at once, and for the QUIC-stream ones the
    /// anchors are byte offsets that each start at zero — so a consumer
    /// grouping by `(flow_id, origin)` would put two streams' byte 0 in one
    /// space and read two distinct messages as one. That is the same silent
    /// wrongness [`Self::anchor_space`] exists to prevent, one level down, and
    /// [`origin_code`] cannot express it because the stream's identity is a
    /// number the wire chose.
    ///
    /// It also moves when a list is REPLACED: a flow evicted and reopened under
    /// the same 5-tuple starts a new stream whose offsets restart, so it gets a
    /// new id rather than inheriting coordinates that no longer mean anything.
    pub list_id: u64,
    /// Where the message sits, read according to [`Self::anchor_space`], and
    /// comparable only against another record with the same [`Self::list_id`].
    pub anchor: u64,
    /// The length the framing unit DECLARED, in bytes.
    pub unit_len: u64,
    /// Which message of its framing unit this is, counting from zero. A batch
    /// puts several messages at one anchor and this is what keeps them apart.
    pub batch_index: u32,
    /// Byte offset of this message within its framing unit.
    pub unit_offset: u32,
    /// 0 = direction A, the half that travels from the flow's lower endpoint to
    /// its higher one; 1 = B, the other half. Not a role: the initiator's half
    /// is A or B according to which end sorts lower. The header states the rule
    /// under "WHICH HALF IS `a`".
    pub direction: u8,
    /// 0 = [`Self::anchor`] is a packet index, 1 = a byte offset within one
    /// direction of this list's stream. They are small numbers either way and
    /// cannot be told apart by looking, which is why the record says.
    pub anchor_space: u8,
    /// Which list of this flow the message came out of — see
    /// [`origin_code`].
    pub origin: u8,
    /// The message kind: [`KIND_UNDECODABLE`], or
    /// `wz_session_core::inbound::InboundFrame::kind_code`.
    pub kind: u8,
    /// `FLAG_*` bits. Zero for an ordinary message.
    pub flags: u32,
}

/// R2102 — the number a record's `origin` field carries.
///
/// A function beside the enum's consumer rather than a method on it: the codes
/// are this ABI's, and `wz-capture` must not grow a field whose only meaning is
/// what a C header says about it.
pub fn origin_code(origin: MessageListOrigin) -> u8 {
    match origin {
        MessageListOrigin::Stream => 1,
        MessageListOrigin::Datagram => 2,
        MessageListOrigin::QuicStream(_) => 3,
        MessageListOrigin::QuicDatagram => 4,
        MessageListOrigin::Serial => 5,
    }
}

/// Which FLOW a list belongs to, for the purpose of handing out
/// [`WzDissectRecord::flow_id`].
///
/// The QUIC lists fold into the datagram flow they were recovered from, because
/// that is what a consumer means by "the flow": one UDP conversation, whatever
/// this reader managed to open inside it. The record's `origin` is what says
/// which half of it a message came from.
fn flow_table(origin: MessageListOrigin) -> u8 {
    match origin {
        MessageListOrigin::Stream => 0,
        MessageListOrigin::Datagram
        | MessageListOrigin::QuicStream(_)
        | MessageListOrigin::QuicDatagram => 1,
        MessageListOrigin::Serial => 2,
    }
}

/// What this consumer has taken from one list, and what it last saw there.
#[derive(Debug, Clone)]
struct Mark {
    /// The produced-index up to which records have been handed out. Everything
    /// below this has been delivered or accounted as lost.
    drained: u64,
    /// `MessageList::produced` as of the last walk. Held so that a list which
    /// DISAPPEARS can still be accounted: the difference against `drained` is
    /// what went with it.
    seen: u64,
    /// The id this list's records carry as [`WzDissectRecord::list_id`].
    ///
    /// Kept on the mark rather than in a map of its own because it is born and
    /// dies with the watermark: a slot whose `produced` went backwards is a
    /// different list, and the round that resets the watermark is exactly the
    /// round that must hand out a new coordinate space.
    list_id: u64,
    /// The produced-index up to which this handle has given messages a row
    /// sequence number. A different watermark from `drained`, and it has to be:
    /// a drain into a small buffer leaves `drained` behind while the rows of
    /// those messages are already being issued by the field document.
    numbered: u64,
    /// Which instance of its flow the list belongs to
    /// ([`wz_capture::Dissection::list_birth`]): a flow dropped and opened again
    /// under the same key between two walks is another list even when its
    /// counter has caught up with the one it replaced.
    born: Option<u64>,
    /// The sequence numbers given to the messages still held, as runs. See
    /// [`SeqRun`].
    runs: VecDeque<SeqRun>,
}

/// A stretch of one list's messages that were given CONSECUTIVE row sequence
/// numbers, because one walk saw them all for the first time.
///
/// # Why runs and not one offset per list
///
/// Sequence numbers are handed out in the order the handle first sees rows, and
/// two lists grow in interleaved order: a message of list A, then two of list B,
/// then another of A. A list's numbers are therefore NOT `produced + constant`,
/// and a single offset would give the second message of A the number of the
/// first message of B. One run per walk that found something new keeps the map
/// exact, and adjacent runs that continue each other are joined, so a handle
/// with one busy list holds one run.
///
/// A run is dropped, or cut from the front, as its messages are trimmed away, so
/// the map is never larger than the number of messages still held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SeqRun {
    /// Produced-index of the run's first message.
    first_produced: u64,
    /// The sequence number of that message; the run's others follow by one.
    first_seq: u64,
    /// How many messages.
    len: u64,
}

impl SeqRun {
    /// The sequence number of the message at `produced`, if the run holds it.
    fn seq_of(&self, produced: u64) -> Option<u64> {
        let offset = produced.checked_sub(self.first_produced)?;
        (offset < self.len).then(|| self.first_seq + offset)
    }
}

/// The sequence number of the message at `produced`, among `runs`.
///
/// `runs` is in produced order and disjoint, so a binary search on the run whose
/// first index is at or below `produced` finds the only candidate.
fn seq_in_runs(runs: &[SeqRun], produced: u64) -> Option<u64> {
    let after = runs.partition_point(|run| run.first_produced <= produced);
    runs.get(after.checked_sub(1)?)?.seq_of(produced)
}

/// The last number a window after `after_seq` covers: at most `max_rows`
/// numbers, never past `issued`, and `0` for no limit. One function, so the
/// field documents' windows and the values document's cannot end at different
/// numbers for the same arguments.
fn window_through(issued: u64, after_seq: u64, max_rows: u64) -> u64 {
    if max_rows == 0 {
        issued
    } else {
        issued.min(after_seq.saturating_add(max_rows))
    }
}

/// A since-door of the field writer in one encoding
/// ([`wz_capture::fields_json::fields_json_since_with_heads`] or
/// [`wz_capture::fields_json::fields_cbor_since_with_heads`]): what a
/// since-document door of the handle hands its walk to.
type SinceWriter<D> = fn(
    &wz_capture::Dissection,
    &[u8],
    Option<&wz_capture::payload::formats::FormatMap<'_>>,
    Option<&wz_capture::E2eTable>,
    &str,
    &dyn wz_capture::fields_json::RowCoordinates,
    wz_capture::fields_json::Since,
    &mut wz_capture::fields_json::FieldsMemory,
    Option<&wz_capture::Progress<'_>>,
    wz_capture::fields_json::Heads,
) -> Option<D>;

/// What a [`LiveDissection`] holds on the heap that follows its row count, by
/// structure (open-debt item 924, D7). See [`LiveDissection::memory`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveMemory {
    /// The capture's lists, run maps and logged bytes.
    pub dissection: wz_capture::DissectionMemory,
    /// What the census keeps between calls.
    pub census: wz_capture::FoldMemory,
    /// What the field walks keep between calls: the field document's memory and
    /// the row-facts document's together.
    pub fields: wz_capture::FoldMemory,
    /// The runs that map a message to its number, one per drain mark. The marks
    /// themselves follow the count of lists and are not in the report.
    pub drain: usize,
    /// The word each selector said of each row, which the selection door keeps to
    /// say which moved.
    pub selection: usize,
    /// The QUIC packets the decryptor keeps for a key that has not arrived:
    /// bounded per flow and direction, as the TLS records the dissection keeps
    /// are, and let go of once the flow opens application data.
    pub quic_packets: usize,
    /// What the values door keeps between calls: the payloads its selector
    /// picked past the cursor, until a cursor passes them, and the payload
    /// plane's verdict for every record it judged.
    pub values: usize,
    /// What the handle's judge of the end-to-end frames keeps: what it made of
    /// every frame a profile rule covers in the rows the lists hold, which the
    /// field and selection documents read.
    pub e2e: usize,
    /// The buffer a payload that has to be read whole and came in pieces is put
    /// together in: none until a rule reads one so, and then as long as the
    /// longest one read.
    pub payload_room: usize,
}

impl LiveMemory {
    /// Every structure's bytes together.
    pub fn total(&self) -> usize {
        self.dissection.total()
            + self.census.total()
            + self.fields.total()
            + self.drain
            + self.selection
            + self.quic_packets
            + self.values
            + self.e2e
            + self.payload_room
    }
}

/// What [`LiveDissection::reassembled_bytes`] answers.
///
/// Three answers and not [`wz_capture::MessageBytes`]'s three, because the
/// question is narrower: the record either completed a chain or it did not, and
/// only a record that DID can have lost its buffer since.
pub enum ReassembledBytes<'a> {
    /// The buffer the chain was joined in — the referent of the row's
    /// `above_transport.fields` and `above_transport.carried` spans.
    Joined(std::borrow::Cow<'a, [u8]>),
    /// The record names no message this handle still holds, or one whose joined
    /// buffer it let go of to stay inside the byte ceiling.
    Retired,
    /// The record's message did not complete a fragment chain, so there is no
    /// joined buffer to hand back — structurally, for this record.
    NotReassembled,
}

/// The number the first packet of each container not yet released took, oldest
/// first, from the container numbered `base` to the one followed now.
///
/// Bookkeeping of where the containers began and not evidence read from them:
/// the one way an entry leaves is the release of its container, which moves
/// the base past it by the entries let go of, so the base is always the number
/// of the container at the front and the count of containers released.
#[derive(Debug)]
struct ContainerStarts {
    /// The number of the container at the front of `starts`.
    base: usize,
    starts: VecDeque<usize>,
}

impl ContainerStarts {
    /// Container 0, whose first packet is packet 0.
    fn new() -> Self {
        Self {
            base: 0,
            starts: VecDeque::from([0]),
        }
    }

    /// The container after the newest one noted began at `first_packet`.
    fn push(&mut self, first_packet: usize) {
        self.starts.push_back(first_packet);
    }

    /// How many containers were released: every one numbered below this.
    fn released(&self) -> usize {
        self.base
    }

    /// The number the first packet of container `number` took, or `None`
    /// for a container released or not begun.
    fn first_packet(&self, number: usize) -> Option<usize> {
        self.starts.get(number.checked_sub(self.base)?).copied()
    }

    /// The containers numbered below `below` are released. The container
    /// followed now is never let go of: its entry is the one the next
    /// container's is pushed after.
    fn release_below(&mut self, below: usize) {
        let went = below
            .saturating_sub(self.base)
            .min(self.starts.len().saturating_sub(1));
        self.starts.drain(..went);
        self.base += went;
    }
}

/// R2102 (open-debt item 524) — a dissection that outlives the call that made
/// it, fed incrementally and drained into the caller's buffer.
///
/// This is the type behind the opaque `wz_dissect_live *` the header declares.
/// See the module doc for why it exists and what makes its bookmarks sound.
pub struct LiveDissection {
    dissection: Dissection,
    marks: BTreeMap<(FlowKey, MessageListOrigin), Mark>,
    /// The same watermarks, for each datagram flow's SCOUTING
    /// list. A map of its own because that list is not in the enumeration the
    /// map above is keyed by (see [`ORIGIN_SCOUTING`]); the bookkeeping is the
    /// same function, [`advance`].
    scouting_marks: BTreeMap<FlowKey, Mark>,
    flow_ids: BTreeMap<(FlowKey, u8), u64>,
    /// ONE counter behind BOTH [`WzDissectRecord::flow_id`] and
    /// [`WzDissectRecord::list_id`], so the two are never the same number by
    /// accident. Two counters would each start at zero, and a consumer that
    /// read the wrong field would get a plausible answer for a while — which is
    /// the failure mode worth spending a few integers to remove.
    next_id: u64,
    /// The next row sequence number to hand out, starting at 1 so that a cursor
    /// of 0 means "before the first row" and needs no second spelling. Its own
    /// counter and NOT `next_id`: list and flow ids are coordinate spaces a
    /// consumer must not confuse with each other, and a row number is a count of
    /// rows issued, which no other id is.
    next_seq: u64,
    /// The words [`Self::selection_since`] said last time, per selector: what lets
    /// it report an earlier row whose word has moved. On the handle because the
    /// handle is the only thing that knows what it has said, as `cursor` is for
    /// what it has read. One selector's memory is the default; see
    /// [`Self::set_selector_memories`].
    selection_said: wz_capture::selection_json::SelectionMemories,
    /// The census planes' folds, kept between calls of [`Self::census`] for the
    /// selectors it was asked under (one unless [`Self::set_selector_memories`]
    /// says more), so a census drawn again folds the messages that arrived and not
    /// the whole capture.
    ///
    /// Behind a lock because `census` takes `&self` and a const handle may be
    /// read from more than one thread: two callers serialise on the memory and
    /// each gets the document for the state it saw, where a bare cell would make
    /// the second a data race across the C boundary.
    census_memory: std::sync::Mutex<wz_capture::CensusMemory>,
    /// The digests of the rows [`Self::fields_since`] wrote, and the state of the
    /// capture it wrote them in: what lets it say which rows moved.
    fields_memory: wz_capture::fields_json::FieldsMemory,
    /// The same for [`Self::row_facts_since`], whose rows leave their trees out:
    /// a memory per shape, so neither door's walk begins again for the other's.
    facts_memory: wz_capture::fields_json::FieldsMemory,
    /// The row-facts document the last call wrote and nobody has taken yet: the
    /// answer of one call, held only until [`Self::take_row_facts`] copies it out.
    facts_held: Vec<u8>,
    /// The rows [`Self::session_table_since`] has written, by what names each,
    /// and the rows that went: what lets it write only the rows that moved.
    session_memory: wz_capture::session_table_json::SessionTableMemory,
    /// The rows [`Self::transfers_since`] has written.
    transfers_memory: wz_capture::transfers_json::TransfersMemory,
    /// The payloads [`Self::field_values_since`] holds for each asker of it, past
    /// the cursor that one last asked at (one asker unless
    /// [`Self::set_selector_memories`] says more).
    values_memory: wz_capture::field_values::ValuesMemory,
    /// The one judge of the end-to-end frames this handle keeps, for the
    /// declaration text it was last asked under: the field documents' blocks
    /// and the selection documents' `e2e` terms read what it judged, in capture
    /// order over the whole capture.
    e2e_memory: wz_capture::E2eMemory,
    /// What every door that reads payloads by declarations puts one together in
    /// when the format goes over every byte and the payload came in pieces: one
    /// buffer, lent to a call and taken back after it, so a walk over many such
    /// payloads allocates once. Let go of with the containers a release drops.
    payload_room: Vec<u8>,
    /// The callback long calls ask how they are going, if the caller set one.
    progress: Option<ProgressHook>,
    lost: u64,
    /// R2373 (open-debt item 661) — how far into a capture CONTAINER this
    /// handle has read, for [`Self::follow`].
    ///
    /// On the handle rather than beside it because it is the only thing that
    /// knows what it has already consumed, and it is the thing that must know:
    /// a follower hands over the whole prefix every call, so a cursor the
    /// CALLER held would be a second place the same fact lived, and the two
    /// would part the first time a call returned an error.
    ///
    /// [`Self::from_capture`] leaves it at the end of the file it read, which
    /// is what lets a replayed handle be followed as the writer appends more.
    cursor: CaptureCursor,
    /// Where each container not yet released began, which
    /// [`Self::release_containers`] turns a container's number into, since the
    /// dissection lets go of what it keeps by packet.
    container_starts: ContainerStarts,
    /// The keys this handle decrypts TLS and QUIC with (the capture's own
    /// Decryption Secrets Blocks as the feed meets them, and every key log
    /// [`Self::add_keylog`] was handed) and one opener per flow it began. Shown
    /// every packet as the handle takes it in, so a QUIC payload reaches its
    /// opener while it exists, and run after every feed, so a record is opened
    /// and a recovered stream framed in the call that brought it.
    keys: wz_tls_record::pass::LiveDecryptor,
}

impl LiveDissection {
    /// A handle reading under `limits`.
    pub fn new(limits: DissectionLimits) -> Self {
        Self::over(Dissection::with_limits(limits))
    }

    /// A handle reading under `limits` that takes the packets of
    /// `serial_linktypes` for raw zenoh serial bytes, from its first packet
    /// ([`wz_capture::Dissection::declare_serial_linktypes`]).
    pub fn new_declaring(limits: DissectionLimits, serial_linktypes: &[u32]) -> Self {
        let mut dissection = Dissection::with_limits(limits);
        dissection.declare_serial_linktypes(serial_linktypes);
        Self::over(dissection)
    }

    /// R2171 (open-debt item 547) — a handle over a capture FILE already read.
    ///
    /// # Why this reads the file through `Dissection` rather than per packet
    ///
    /// The obvious shape is to open the container here and call [`Self::push`]
    /// per packet, and it is wrong in a way that is silent. `from_capture_*`
    /// dispatches on the magic and carries what only the FILE knows: a pcapng's
    /// per-interface link types (`push_packet_on`, which this type's `push` has
    /// no way to reach), its Decryption Secrets Blocks, its Interface
    /// Statistics, and the `finish()` that spends the gap patience a file's end
    /// makes final. A loop here would drop all four, so a frozen capture would
    /// read one way through the document doors and another way through this
    /// one — which is the second reader of the same bytes that this crate keeps
    /// removing, arriving inside it.
    ///
    /// So the file is read by the reader every other door uses, and this type
    /// wraps the result. What it inherits with it is the packet coordinate:
    /// `Dissection::next_packet_index` is where a later [`Self::push`] resumes,
    /// so a live source continuing after the file cannot land on a coordinate
    /// the file already spent.
    ///
    /// R2373 (open-debt item 661) — it now reads the file through
    /// [`Self::follow`], which is the same walk a GROWING container gets, and
    /// then requires the container to have ENDED on a block boundary. Two
    /// things come of that. The handle's cursor is left at the file's end, so a
    /// replay may be followed as the writer appends — the two doors compose
    /// rather than excluding each other. And "the frozen door and the growing
    /// door read these bytes the same way" stops being a claim in a comment: it
    /// is one function calling the other.
    pub fn from_capture(bytes: &[u8], limits: DissectionLimits) -> Result<Self, CaptureError> {
        let mut me = Self::over(Dissection::with_limits(limits));
        let walked = me.follow(bytes);
        me.read_to_the_end(walked, bytes)
    }

    /// [`Self::from_capture`] over a capture this handle is LENT rather than
    /// handed (open-debt item 924, `docs/dissect-row-index.md` step 3): it keeps
    /// no copy of a TCP stream's bytes that sit in `capture`, and reads them
    /// there again when a message is read. Every answer is the one
    /// [`Self::from_capture`] gives over the same bytes.
    pub fn from_capture_lent(
        capture: Arc<dyn LentCapture>,
        limits: DissectionLimits,
    ) -> Result<Self, CaptureError> {
        let mut me = Self::over(Dissection::with_limits(limits));
        let walked = me.follow_lent(capture.clone());
        me.read_to_the_end(walked, capture.bytes())
    }

    /// What a FILE asks of a walk over the whole of it, which `walked` is: that
    /// it read, that it ended on a block boundary, and then the end.
    fn read_to_the_end(
        self,
        walked: Result<usize, FollowError>,
        bytes: &[u8],
    ) -> Result<Self, CaptureError> {
        let mut me = self;
        walked.map_err(|e| match e {
            FollowError::Capture(c) => c,
            // Unreachable from a fresh cursor: nothing has been consumed, so
            // no prefix can be shorter than it. Mapped rather than unwrapped
            // because a panic here would be this door's answer to a caller's
            // capture, and it has a better one.
            FollowError::Shrank { .. } => {
                CaptureError::Pcapng(wz_capture::pcapng::PcapngError::Truncated { offset: 0 })
            }
        })?;
        if me.followed() != bytes.len() {
            // A FILE does not grow, so the tail a follower would wait for is a
            // truncation here. Reported through the format the container turned
            // out to be, which is what the whole-file readers did.
            return Err(if wz_capture::pcapng::looks_like_pcapng(bytes) {
                CaptureError::Pcapng(wz_capture::pcapng::PcapngError::Truncated {
                    offset: me.followed(),
                })
            } else {
                CaptureError::Pcap(wz_capture::pcap::PcapError::TruncatedRecordHeader {
                    index: me.dissection.next_packet_index(),
                })
            });
        }
        // R311y610 — a FILE has a last packet, so the patience an open gap is
        // waiting on will never be spent. This is the caller that knows it, and
        // it is the one thing `follow` deliberately does not do.
        //
        // R2453 (open-debt item 700) — through [`Self::end`], which is that act
        // given a name so a LIVE feed can perform it too. One call site rather
        // than two: a door that ended a feed differently from the way a file
        // ends one is exactly the divergence this round is closing.
        me.end();
        Ok(me)
    }

    /// R2373 (open-debt item 661) — FEED A GROWING CAPTURE CONTAINER into this
    /// handle. Returns how many packets became readable.
    ///
    /// `bytes` is the whole container prefix the caller holds, from offset
    /// zero, on every call. The handle remembers how far into it has been
    /// parsed and consumes only the blocks that completed since the last call,
    /// so a message whose bytes span two calls is decoded exactly ONCE and
    /// every coordinate, count and budget continues.
    ///
    /// See [`wz_capture::Dissection::follow_container`] for why the whole
    /// prefix rather than the new tail, and why re-reading the prefix each
    /// window fails on correctness rather than on speed.
    ///
    /// A prefix that ends in the middle of a block is LEGAL and consumes
    /// nothing extra; the next call with more bytes decodes that block. It does
    /// not call `finish`, because a container still being written has no last
    /// packet.
    pub fn follow(&mut self, bytes: &[u8]) -> Result<usize, FollowError> {
        let read = self
            .dissection
            .follow_container_tapped(&mut self.cursor, bytes, &mut self.keys);
        self.keys.run(&mut self.dissection);
        read
    }

    /// [`Self::follow`] over a container this handle is LENT: see
    /// [`wz_capture::Dissection::follow_lent`] for what the handle then holds,
    /// and [`LentCapture`] for what the lender keeps.
    pub fn follow_lent(&mut self, capture: Arc<dyn LentCapture>) -> Result<usize, FollowError> {
        let read = self
            .dissection
            .follow_lent_tapped(&mut self.cursor, capture, &mut self.keys);
        self.keys.run(&mut self.dissection);
        read
    }

    /// Fold an NSS key log into the keys this handle decrypts with, open what
    /// it now can, and return how many connections the text named.
    ///
    /// A TLS flow the handle has opened nothing of so far -- no key was held
    /// for it, or the keys held were another connection's -- is opened from
    /// the oldest record it still keeps, so its messages become rows now, at
    /// the packets that carried their records. A flow already opened goes on
    /// from where it stopped. A QUIC flow that opened no application data is
    /// passed again over the packets the handle kept of it, through a fresh
    /// opener. The text is parsed and dropped; only the secrets it names are
    /// kept, and never written anywhere.
    pub fn add_keylog(&mut self, text: &[u8]) -> usize {
        let named = self.keys.absorb(text);
        self.keys.run(&mut self.dissection);
        named
    }

    /// THE CONTAINER BEING FOLLOWED HAS ENDED, and `bytes` is the NEXT container
    /// of the same capture, from its first byte: a whole container with its own
    /// headers, as a writer that splits one capture into several files writes
    /// it. Returns the number the next container's first packet takes, and what
    /// [`Self::follow`] of `bytes` returns.
    ///
    /// Nothing of the dissection begins again: the flows and their sessions, a
    /// fragment chain still open, the counts of what was lost and what a ceiling
    /// took, the census's memory and the decryption keys go on as they would
    /// within one container. What begins again is the walk of the container. Its
    /// packets are numbered on from the last packet this handle numbered, its
    /// sections are named after the ones before it, and the Decryption Secrets
    /// budget is the capture's (see [`CaptureCursor::next_container`]).
    ///
    /// A handle that has read nothing of any container is not moved: this is
    /// then [`Self::follow`]. The move stands when `bytes` does not read, so a
    /// caller hands the next container to [`Self::follow`] as it grows.
    pub fn follow_next(&mut self, bytes: &[u8]) -> (usize, Result<usize, FollowError>) {
        let first_packet = self.move_on();
        (first_packet, self.follow(bytes))
    }

    /// [`Self::follow_next`] over a next container this handle is LENT, as
    /// [`Self::follow_lent`] is lent one. The containers lent before it stay
    /// lent: what the handle kept of them is read there until
    /// [`Self::oldest_container`] says the handle reads them no more.
    pub fn follow_next_lent(
        &mut self,
        capture: Arc<dyn LentCapture>,
    ) -> (usize, Result<usize, FollowError>) {
        let first_packet = self.move_on();
        (first_packet, self.follow_lent(capture))
    }

    /// End the walk of the container followed now and begin the next one's,
    /// unless nothing of any container has been read; the number the next
    /// container's first packet takes.
    fn move_on(&mut self) -> usize {
        let first_packet = self.dissection.next_packet_index();
        if self.cursor.consumed() > 0 {
            self.cursor = self.cursor.next_container(first_packet);
            self.container_starts.push(first_packet);
            self.fields_memory.forget_container();
            self.facts_memory.forget_container();
        }
        first_packet
    }

    /// THE CONTAINERS NUMBERED BELOW `below` ARE GONE: the tool writing the
    /// capture deleted them. The handle lets go of everything it kept from them
    /// and returns how many messages and scouting datagrams went, or `None`,
    /// changing nothing, when `below` is past the container followed now.
    ///
    /// Containers are numbered as [`Self::oldest_container`] numbers them, and
    /// what goes is what came in a packet numbered below the first packet of
    /// container `below` (see [`wz_capture::Dissection::release_containers`]).
    /// A `below` at or under what was released before lets go of nothing.
    ///
    /// To every other door it is a front trim, as a ceiling's is: a drain hands
    /// out no record of a message that went, and the documents read what is
    /// held. It is not a loss by this reader, so [`Self::lost`] does not move:
    /// every list is settled first, so what a ceiling took before this call is
    /// counted there, and the drain's watermarks then step over what this call
    /// took. Afterwards the handle reads no container numbered below `below`.
    pub fn release_containers(&mut self, below: usize) -> Option<u64> {
        if below > self.cursor.container() {
            return None;
        }
        if below <= self.container_starts.released() {
            return Some(0);
        }
        let first_packet = self.container_starts.first_packet(below)?;
        self.drain(&mut []);
        let now = self.dissection.release_containers(below, first_packet);
        self.step_over_released();
        self.container_starts.release_below(below);
        self.payload_room = Vec::new();
        Some(now.messages + now.scouting)
    }

    /// Bring every drain watermark up to the oldest message its list still
    /// holds, counting nothing as lost: the step [`Self::release_containers`]
    /// takes after the lists were settled, so the next drain neither hands out
    /// what went nor reads it as taken by a ceiling.
    fn step_over_released(&mut self) {
        let Self {
            dissection,
            marks,
            scouting_marks,
            ..
        } = self;
        for (flow, origin, list) in dissection.message_lists_with_origin() {
            if let Some(mark) = marks.get_mut(&(flow, origin)) {
                mark.drained = mark.drained.max(list.produced() - list.len() as u64);
            }
        }
        for flow in dissection.datagram_flows() {
            if let Some(mark) = scouting_marks.get_mut(&flow.flow) {
                let list = flow.scouting();
                mark.drained = mark.drained.max(list.produced() - list.len() as u64);
            }
        }
    }

    /// WHICH CONTAINERS THE HANDLE STILL NEEDS: `(oldest, current)`, where
    /// `current` is the number of the container followed now (`0` for the
    /// first, one more for each [`Self::follow_next`] that moved the handle on)
    /// and `oldest` the number of the oldest container a kept message's bytes
    /// are still read from, which is `current` when the handle reads none
    /// from an earlier one.
    ///
    /// A container numbered below `oldest` is never read again: a message is
    /// kept where the container being followed holds it, so no later message
    /// can be kept in an earlier one. A handle that copied a container reads
    /// nothing from it, and its number never holds `oldest` back. After
    /// [`Self::release_containers`], `oldest` is never below the number it was
    /// given. The answer is a pass over the places the handle keeps.
    pub fn oldest_container(&self) -> (usize, usize) {
        let current = self.cursor.container();
        let oldest = self
            .dissection
            .oldest_lent_container()
            .map_or(current, |held| held.min(current));
        (oldest, current)
    }

    /// How many bytes of the container [`Self::follow`] has consumed.
    ///
    /// A consumer that already knows how far its writer's cursor reached does
    /// not need this. It exists for the one thing the caller cannot otherwise
    /// see: whether a prefix ended mid-block, which is the difference between
    /// "nothing new was written" and "a block is half here".
    pub fn followed(&self) -> usize {
        self.cursor.consumed()
    }

    /// The one constructor both of the above go through.
    fn over(dissection: Dissection) -> Self {
        Self {
            dissection,
            marks: BTreeMap::new(),
            scouting_marks: BTreeMap::new(),
            flow_ids: BTreeMap::new(),
            next_id: 0,
            next_seq: 1,
            selection_said: wz_capture::selection_json::SelectionMemories::default(),
            census_memory: std::sync::Mutex::new(wz_capture::CensusMemory::new()),
            fields_memory: wz_capture::fields_json::FieldsMemory::new(),
            facts_memory: wz_capture::fields_json::FieldsMemory::with_trees(
                wz_capture::fields_json::Trees::Left,
            ),
            facts_held: Vec::new(),
            session_memory: wz_capture::session_table_json::SessionTableMemory::new(),
            transfers_memory: wz_capture::transfers_json::TransfersMemory::new(),
            values_memory: wz_capture::field_values::ValuesMemory::new(),
            e2e_memory: wz_capture::E2eMemory::new(),
            payload_room: Vec::new(),
            progress: None,
            lost: 0,
            cursor: CaptureCursor::new(),
            container_starts: ContainerStarts::new(),
            keys: wz_tls_record::pass::LiveDecryptor::new(),
        }
    }

    /// Feed one captured packet.
    ///
    /// `ts_ns` is [`NO_TIMESTAMP`] for a source with no clock, which leaves the
    /// observer's clock where it is — the honest answer, and the behaviour
    /// `push_packet` has always had for a caller with nothing to say about
    /// time.
    ///
    /// The reading goes in whole: every nanosecond digit the caller's clock
    /// gave comes back out on the records this packet's messages produce.
    pub fn push(&mut self, link_type: u32, ts_ns: u64, bytes: &[u8]) {
        let ts_nanos = if ts_ns == NO_TIMESTAMP {
            None
        } else {
            Some(ts_ns)
        };
        let at = self.dissection.next_packet_index();
        self.dissection
            .push_packet_at_nanos(link_type, at, ts_nanos, bytes);
        // The packet the follow doors show the decryptor as their tap, shown
        // here by hand: a QUIC payload exists only in this call.
        self.keys
            .offer_packet(&self.dissection, link_type, at, bytes);
        self.keys.run(&mut self.dissection);
    }

    /// The packet index the NEXT push will anchor its messages to, which on a
    /// handle fed only by [`Self::push`] is also the number of pushes.
    ///
    /// R2171 — read off the dissection rather than counted here. A second
    /// counter beside the engine's own was the same fact in two places, and
    /// [`Self::from_capture`] is where the two would have parted: the file
    /// reader advances the engine's coordinate and could not touch a private
    /// field of this type.
    pub fn pushes(&self) -> usize {
        self.dissection.next_packet_index()
    }

    /// The SETTLED INSTANT, in nanoseconds on the clock of
    /// [`WzDissectRecord::ts_ns`]: no message decoded after this call carries an
    /// earlier `ts_ns`. It is the instant of the packet that carried the first
    /// byte of the earliest message still being assembled, or the latest
    /// instant pushed when none is; [`NO_TIMESTAMP`] until a packet carried an
    /// instant. See [`wz_capture::Dissection::settled_ns`].
    ///
    /// Read after a drain that emptied the handle, it is where the records
    /// already taken can be put in time order for good: a record drained later
    /// cannot sort before it. That is what [`Self::drain`] cannot promise by
    /// itself, since it hands records out as their lists produce them.
    pub fn settled_ns(&self) -> u64 {
        self.dissection.settled_ns().unwrap_or(NO_TIMESTAMP)
    }

    /// Messages that were decoded and then discarded — by a ceiling trimming a
    /// list, or by a flow being evicted — before this consumer drained them.
    ///
    /// Cumulative and monotone. A live tap renders it beside its own counts: a
    /// non-zero value is the one thing that separates "the link went quiet"
    /// from "this reader could not keep up".
    pub fn lost(&self) -> u64 {
        self.lost
    }

    /// What this handle holds on the heap that follows its row count, by
    /// structure (open-debt item 924, D7): the dissection's lists and run maps,
    /// what the census, the field walk, the values door and the end-to-end judge
    /// keep for the next call, and the drain's bookkeeping.
    ///
    /// A lower bound on the process's heap for this handle, and a figure in
    /// bytes allocated. A program that opens captures budgets by it; the memory
    /// gate compares it with what the allocator counted.
    pub fn memory(&self) -> LiveMemory {
        let census = self
            .census_memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .memory();
        LiveMemory {
            dissection: self.dissection.memory(),
            census,
            selection: self.selection_said.memory(),
            // Both shapes' memories: what the field walks keep between calls.
            fields: {
                let (trees, facts) = (self.fields_memory.memory(), self.facts_memory.memory());
                wz_capture::FoldMemory {
                    payload_rows: trees.payload_rows + facts.payload_rows,
                    exchange_rows: trees.exchange_rows + facts.exchange_rows,
                    row_digests: trees.row_digests + facts.row_digests,
                }
            },
            drain: self
                .marks
                .values()
                .chain(self.scouting_marks.values())
                .map(|mark| mark.runs.capacity() * std::mem::size_of::<SeqRun>())
                .sum::<usize>(),
            quic_packets: self.keys.quic_packets_memory(),
            values: self.values_memory.memory(),
            e2e: self.e2e_memory.memory(),
            payload_room: self.payload_room.capacity(),
        }
    }

    /// Fill `out` with the messages decoded since the last drain, and return
    /// how many were written.
    ///
    /// # The walk always completes, and the WRITING may not
    ///
    /// Every list is visited on every call even after `out` is full. That is
    /// deliberate and it is what makes [`Self::lost`] sound: a list is known to
    /// have been evicted only by its ABSENCE from a complete walk, and a drain
    /// that stopped early would have to treat "not reached" and "gone" the
    /// same. Visiting a list costs a lookup, not a walk of its messages, so a
    /// small buffer does not turn into a large cost.
    ///
    /// # Order
    ///
    /// Records come out grouped by list, and each list in produced order. They
    /// are NOT globally sorted by time — a consumer wanting that sorts by
    /// [`WzDissectRecord::ts_ns`], which is on every record for that reason.
    /// Sorting here would mean holding messages back until it was known that
    /// nothing older could still arrive, which on a live link is never.
    pub fn drain(&mut self, out: &mut [WzDissectRecord]) -> usize {
        // Destructured so the walk over `dissection` and the bookkeeping in the
        // three maps are disjoint borrows rather than one borrow of `self`.
        let Self {
            dissection,
            marks,
            scouting_marks,
            flow_ids,
            next_id,
            next_seq,
            lost,
            ..
        } = self;

        let mut written = 0usize;
        let mut present: BTreeSet<(FlowKey, MessageListOrigin)> = BTreeSet::new();

        for (flow, origin, list) in dissection.message_lists_with_origin() {
            let key = (flow, origin);
            present.insert(key);

            let produced = list.produced();
            let born = dissection.list_birth(&flow, origin);
            let mark = marks
                .entry(key)
                .or_insert_with(|| fresh_mark(next_id, born));
            let first_held = advance(
                mark,
                produced,
                list.len() as u64,
                born,
                next_id,
                next_seq,
                lost,
            );

            let list_id = mark.list_id;
            let flow_id = *flow_ids
                .entry((flow, flow_table(origin)))
                .or_insert_with(|| {
                    let id = *next_id;
                    *next_id += 1;
                    id
                });

            // The rows not yet handed out, as many as the buffer has room for,
            // read as one run rather than looked up one position at a time.
            let start = (mark.drained - first_held) as usize;
            let take = (produced.saturating_sub(mark.drained) as usize).min(out.len() - written);
            for frame in list.heads_from(start).take(take) {
                out[written] = record_of(&frame, flow_id, list_id, origin);
                written += 1;
                mark.drained += 1;
            }
        }

        // A list this walk did NOT see is gone, and so is whatever it still
        // held for this consumer. Retiring the mark with it keeps the map the
        // size of the live table rather than of every flow ever seen.
        marks.retain(|key, mark| {
            if present.contains(key) {
                return true;
            }
            *lost += mark.seen - mark.drained;
            false
        });

        // THE SCOUTING LISTS, after every message list, under the
        // same watermark rule. Before this a discovery capture drained to
        // nothing: R2629 put Scout and Hello on the field document's rows, and
        // a consumer whose message list stands on these records had no row to
        // stand them on.
        //
        // A flow whose scouting list has never produced anything mints no id —
        // most datagram flows are sessions and would otherwise burn a
        // coordinate space each on a list that stays empty. A flow that HAS a
        // mark is always walked, so a list emptied by eviction is still
        // reconciled.
        let mut scouting_present: BTreeSet<FlowKey> = BTreeSet::new();
        for flow in dissection.datagram_flows() {
            let list = flow.scouting();
            let produced = list.produced();
            if produced == 0 && !scouting_marks.contains_key(&flow.flow) {
                continue;
            }
            scouting_present.insert(flow.flow);
            let born = dissection.list_birth(&flow.flow, MessageListOrigin::Datagram);
            let mark = scouting_marks
                .entry(flow.flow)
                .or_insert_with(|| fresh_mark(next_id, born));
            let first_held = advance(
                mark,
                produced,
                list.len() as u64,
                born,
                next_id,
                next_seq,
                lost,
            );
            let list_id = mark.list_id;
            // The datagram table's flow id: a scouting list is one more list
            // of the same UDP conversation, as the QUIC lists are.
            let flow_id = *flow_ids
                .entry((flow.flow, flow_table(MessageListOrigin::Datagram)))
                .or_insert_with(|| {
                    let id = *next_id;
                    *next_id += 1;
                    id
                });
            while mark.drained < produced && written < out.len() {
                let idx = (mark.drained - first_held) as usize;
                let Some(datagram) = list.get(idx) else {
                    break;
                };
                out[written] = record_of_scouting(&datagram, flow_id, list_id);
                written += 1;
                mark.drained += 1;
            }
        }
        scouting_marks.retain(|key, mark| {
            if scouting_present.contains(key) {
                return true;
            }
            *lost += mark.seen - mark.drained;
            false
        });

        written
    }

    /// R2205 (open-debt item 560) — THE BYTES one drained record was decoded
    /// from, found by the coordinates that record already carries.
    ///
    /// The walk from record to frame moved to `Self::resolve`,
    /// which [`Self::reassembled_bytes`] shares.
    ///
    /// # Why the RECORD is the key and not a span
    ///
    /// The obvious door takes `(list_id, direction, start, end)` and hands back
    /// that range. It cannot be written, and the reason is a measurement rather
    /// than a preference: locating a message inside its framing unit needs
    /// `PassiveFrame::prefix_width`, and [`WzDissectRecord`] does not carry it —
    /// `anchor` names the unit's LENGTH PREFIX, not its body. A consumer asked
    /// for a span would therefore be asked to re-derive this crate's framing
    /// rule from coordinates that cannot express it, which is the second reader
    /// of the same bytes `wz-capture` keeps removing.
    ///
    /// Handing back the record instead costs the consumer nothing — it is the
    /// value it just drained — and it makes an unanswerable question
    /// unaskable: there is no way to name a range that is not a message.
    ///
    /// # How a record is resolved back to a frame
    ///
    /// `list_id` names the list through the same watermark map that issued it,
    /// so a list that has been REPLACED cannot be reached by an old record's id
    /// — the successor got a new one, which is `Mark::list_id`'s whole
    /// purpose. Inside the list, `(direction, anchor, batch_index)` is exact:
    /// two messages of one list in one direction share an anchor only when they
    /// are in the same framing unit, and `batch_index` is what tells those
    /// apart.
    ///
    /// A record whose message has since been trimmed away resolves to nothing
    /// and is answered `Retired` — the same word `wz-capture` uses for bytes a
    /// ceiling took, because from the consumer's side it is the same fact.
    pub fn message_bytes(&self, record: &WzDissectRecord) -> wz_capture::MessageBytes<'_> {
        match self.resolve(record) {
            Ok((flow, origin, index, _)) => self.dissection.message_bytes_at(flow, origin, index),
            Err(answer) => answer,
        }
    }

    /// THE JOINED BUFFER of the record that completed a fragment
    /// chain: the bytes `above_transport.fields` and `above_transport.carried`
    /// index, for exactly the row whose `carried_state` is `reassembled`.
    ///
    /// Resolved through the same record-to-frame walk as [`Self::message_bytes`],
    /// so the two doors cannot disagree about which message a record names.
    /// They differ in WHICH bytes of that message they hand back, and that is
    /// the whole reason there are two: `message_bytes` answers with the bytes
    /// the row's own `fields` were walked from — for a completing `Fragment`,
    /// the fragment as it crossed the wire — and this answers with the buffer
    /// the chain was joined in, which never crossed the wire in one piece.
    pub fn reassembled_bytes(&self, record: &WzDissectRecord) -> ReassembledBytes<'_> {
        let frame = match self.resolve(record) {
            Ok((_, _, index, list)) => match list.get(index) {
                Some(frame) => frame,
                None => return ReassembledBytes::Retired,
            },
            Err(wz_capture::MessageBytes::NoSource(_)) => return ReassembledBytes::NotReassembled,
            Err(_) => return ReassembledBytes::Retired,
        };
        match &frame.carried {
            // What the frame has in its place is a stand-in.
            wz_session_core::passive::Carried::Reassembled { .. } if frame.body.is_let_go() => {
                ReassembledBytes::Retired
            }
            // Owned: the joined buffer lives in the decoded frame, which is the
            // reader's only while it reads it (open-debt item 924).
            wz_session_core::passive::Carried::Reassembled { joined, .. } => {
                ReassembledBytes::Joined(std::borrow::Cow::Owned(joined.clone()))
            }
            _ => ReassembledBytes::NotReassembled,
        }
    }

    /// The record-to-frame walk both byte doors share: which list the record
    /// came out of, where in it, and the list itself — or the answer to give
    /// when there is no such message.
    ///
    /// The position is found on the row HEADS, which is what the drain wrote
    /// the record from ([`record_of`]), and no row is decoded here. A list that
    /// keeps its rows as index entries (open-debt item 924) decodes a row by
    /// reading its whole framing unit again, so a walk that decoded every row
    /// up to the one asked for cost a unit's decode per row it passed, and
    /// draining a list record by record cost the square of its length in unit
    /// decodes: a 20 KB capture of short datagrams, each read as many
    /// messages, held the `live` fuzz target past its ten seconds.
    #[allow(clippy::type_complexity)]
    fn resolve(
        &self,
        record: &WzDissectRecord,
    ) -> Result<
        (
            wz_capture::link::FlowKey,
            wz_capture::MessageListOrigin,
            usize,
            wz_capture::messages::Messages<'_>,
        ),
        wz_capture::MessageBytes<'_>,
    > {
        let direction = match record.direction {
            0 => Direction::A,
            1 => Direction::B,
            // Not a direction this ABI has, so it names no message. Answered as
            // a miss rather than as a panic: the record crossed a C boundary
            // and this library does not get to assume what is on the other side
            // of it.
            _ => {
                return Err(wz_capture::MessageBytes::Retired(String::from(
                    "no such direction on any message of this reader",
                )))
            }
        };
        // A SCOUTING record's bytes are a whole datagram the
        // caller pushed, which is exactly the answer a transport datagram's
        // record gets: this reader keeps no copy of a pushed packet. Said as
        // that, rather than as "no list carries this id", which would read as
        // a stale record.
        if self
            .scouting_marks
            .values()
            .any(|mark| mark.list_id == record.list_id)
        {
            return Err(wz_capture::MessageBytes::NoSource(
                wz_capture::NoByteSource::CallerHoldsThePacket,
            ));
        }
        let Some((&(flow, origin), _)) = self
            .marks
            .iter()
            .find(|(_, mark)| mark.list_id == record.list_id)
        else {
            return Err(wz_capture::MessageBytes::Retired(String::from(
                "no list of this handle carries that list_id",
            )));
        };
        let Some((_, _, list)) = self
            .dissection
            .message_lists_with_origin()
            .find(|(f, o, _)| *f == flow && *o == origin)
        else {
            return Err(wz_capture::MessageBytes::Retired(String::from(
                "the list this record came out of is no longer held",
            )));
        };
        let Some(index) = list.heads_from(0).position(|head| {
            head.direction == direction
                && head.stream_offset as u64 == record.anchor
                && head.batch_index as u32 == record.batch_index
        }) else {
            return Err(wz_capture::MessageBytes::Retired(String::from(
                "this message is no longer in its list",
            )));
        };
        Ok((flow, origin, index, list))
    }

    /// R2453 (open-debt item 700) — THE ANALYSIS PLANES OF WHAT THIS HANDLE HAS
    /// SEEN, as the same document the capture doors emit.
    ///
    /// `filter` narrows exactly as it does through
    /// [`crate::wz_dissect_pcap_census_where`], and an EMPTY one selects
    /// everything — which is why one method answers both the narrowed question
    /// and the plain one.
    ///
    /// # Nothing here is new aggregation, and that is the point
    ///
    /// The planes were never missing from this half. `wz-capture` computes them
    /// from a `&Dissection`, and this type has held one since R2102, so what
    /// this returns is the SAME emitter the capture doors call rather than a
    /// second one. That matters because the alternative a consumer reaches for
    /// when a library has no door is to aggregate the drained records itself,
    /// which puts a second counter of the same facts in the system — and a
    /// second counter does not fail, it DIVERGES.
    ///
    /// # `&self`, and why that is load-bearing
    ///
    /// Rendering the planes must not change what the tap decodes. Exactly one
    /// act would, and it is not here: giving up on an unfilled reassembly gap.
    /// That is [`Self::end`], and it is a separate call so that a consumer
    /// drawing a window cannot spend it by accident.
    ///
    /// # What it counts: everything the planes folded, trimmed or not
    ///
    /// The census goes on across a front trim ([`wz_capture::CensusMemory`]): it
    /// counts every message its planes have folded since they began, including the ones a ceiling has
    /// since taken, as the field documents and the end-to-end judge of this
    /// handle read them. A record whose declaration was trimmed keeps its key.
    /// The document is the one the whole-capture door writes over a capture that
    /// kept every one of those messages, and its `observed` says how many it
    /// counts (`messages`), how many of them the lists no longer hold
    /// (`trimmed`) and the `interval` of capture packets the first and the last
    /// stand at.
    ///
    /// It counts what it FOLDED: a message that arrived and was trimmed between
    /// two calls was never folded, and `observed.unobserved` counts those since
    /// the planes began. Above 0 the census has a hole, and the caller either
    /// calls more often than its fullest list turns over or opens the handle
    /// with a larger ceiling.
    ///
    /// # What it costs
    ///
    /// The planes are kept between calls, so a census drawn again folds the
    /// messages that arrived, whether or not a ceiling trimmed a list since. They
    /// begin again, over what is held, only where a fold cannot go on at all (a
    /// flow that left the table, a handshake that changes who owns a message
    /// already folded (one that arrives after traffic of its flow; the
    /// handshake that opens a session changes nothing folded and the planes go
    /// on, wherever its flow stands among the others), a message that sorts before one
    /// already folded, a stopped call, a selector whose memory was given up to
    /// make room for another, which with the default of one memory
    /// ([`Self::set_selector_memories`]) is every change of selector) and where
    /// the exchanges still open alone outgrow four times the messages held; then
    /// `trimmed` is 0 again. The node census is kept the same way, goes on
    /// across a message that names a node (each list is kept apart and the lists
    /// are joined at every call, so the bytes a direction carried before its
    /// handshake are credited anew and a late list's nodes are numbered before
    /// later ones, without folding a message again), and begins again with the
    /// other planes, so one document covers one set of messages. Each
    /// scouting list is read once as it grows, and each exchange still open is
    /// judged once and keeps its verdict until a response to it arrives.
    ///
    /// `None` when the callback set by [`Self::set_progress`] stopped the census; the
    /// plane that was being folded is then dropped from the memory and the next call
    /// folds it again.
    pub fn census(&self, filter: &wz_capture::filter::Filter) -> Option<String> {
        let mut memory = self
            .census_memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hook = self.progress;
        let ask = |done: u64, total: u64| asked(hook, done, total);
        let progress = hook.map(|_| wz_capture::Progress::new(&ask));
        wz_capture::census_json::census_json_where_resumable_progress(
            &self.dissection,
            filter,
            &mut memory,
            progress.as_ref(),
        )
    }

    /// SET, OR CLEAR WITH `None`, THE CALLBACK THE LONG CALLS ASK HOW THEY ARE
    /// GOING.
    ///
    /// # What it covers
    ///
    /// [`Self::census`], [`Self::fields_where`], [`Self::fields_since`] and
    /// [`Self::fields_since_windowed`]: the calls whose cost grows with the capture,
    /// tens of seconds on 100 MB. The callback is asked every 256 steps (a message
    /// folded, a row written) with how many are done and how many are expected, and
    /// returns zero to stop the call, which then answers "stopped" and no document.
    ///
    /// # What it does not cover
    ///
    /// The selection documents (their verdict walk is made inside one function that
    /// has no step to report), [`Self::drain`] (which hands out as many records as
    /// the caller's buffer holds and returns, so a caller stops by not calling it
    /// again) and [`Self::follow`]. `total` is a floor: a walk learns how much there
    /// is as it goes, and a cursor or a window passes some of what it counts.
    ///
    /// # After a stop
    ///
    /// The handle is whole and usable. What the stopped call had folded or written is
    /// not kept: the memory it was advancing is dropped and the next call begins it
    /// again, which costs what a first call costs and is never a wrong answer.
    pub fn set_progress(&mut self, hook: Option<ProgressHook>) {
        self.progress = hook;
    }

    /// The work this handle's census memory has done: messages folded, folds
    /// continued and folds started again. What a test reads instead of a clock.
    pub fn census_work(&self) -> wz_capture::FoldStats {
        self.census_memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stats()
    }

    /// WHAT THIS HANDLE STILL HOLDS, beside the ceilings that bound it.
    ///
    /// # `&self`, for the reason [`Self::census`] is
    ///
    /// Counting the lists must not change what the tap decodes, and it does not:
    /// this reads the counts and the earliest instant each list keeps as its
    /// messages come and go, and no message. Unlike the field and selection
    /// documents it joins no row to a record, so it needs none of the ids a drain
    /// settles and a consumer can call it as often as it draws.
    ///
    /// # What it costs
    ///
    /// One figure per list and per flow ([`wz_capture::retention_json::Retention::of`]),
    /// whatever the lists hold.
    ///
    /// # Why a document and not a struct
    ///
    /// The retention is several ceilings over several scopes, and a fixed
    /// out-struct would freeze today's axes into the ABI. A document carries a
    /// revision and a pinned key set, so an axis that arrives later is an
    /// expressible edit, which is the argument every other read here already
    /// made.
    pub fn retention(&self) -> String {
        wz_capture::retention_json::retention_json(&self.dissection)
    }

    /// WHAT THIS HANDLE HOLDS IN MEMORY, by structure: [`Self::memory`] as the
    /// `memory` document.
    ///
    /// # `&self`, for the reason [`Self::retention`] is
    ///
    /// The structures are counted in place, so asking changes nothing the next
    /// drain returns.
    ///
    /// # A document and not a struct
    ///
    /// The structures a handle holds are the ones this library has today, and a
    /// new one (a list kind, a fold's plane) is a new key, which a reader by name
    /// does not see. A fixed record would have moved the ABI for each. Every value
    /// is a number of bytes allocated, `scope` says only the structures that
    /// follow the row count are counted (so the figure is the row-following part
    /// of the heap, not all of it), and `total` is the sum so a reader does not
    /// add what a later revision may group differently.
    pub fn memory_json(&self) -> String {
        use std::fmt::Write as _;
        let m = self.memory();
        let l = &m.dissection.lists;
        let mut s = String::from("{");
        wz_capture::doc_revision::envelope_into(wz_capture::doc_revision::MEMORY, &mut s);
        let _ = write!(
            s,
            ",\"unit\":\"bytes\",\"scope\":\"rows\",\"total\":{},\
             \"lists\":{{\"rows\":{},\"unit_log\":{},\"whole_rows\":{},\"sparse\":{},\
             \"wire_ends\":{},\"joined\":{},\"chains\":{},\"small\":{}}},\
             \"streams\":{{\"kept\":{},\"runs\":{},\"pending\":{}}},\
             \"plaintext\":{},\"tls_records\":{},\"quic_packets\":{},\"scouting\":{},\
             \"packets\":{},\"selection\":{},\
             \"census\":{{\"payload_rows\":{},\"exchange_rows\":{},\"row_digests\":{}}},\
             \"fields\":{{\"payload_rows\":{},\"exchange_rows\":{},\"row_digests\":{}}},\
             \"values\":{},\"e2e\":{},\"payload_room\":{},\"drain\":{}}}",
            m.total(),
            l.rows,
            l.unit_log,
            l.whole_rows,
            l.sparse,
            l.wire_ends,
            l.joined,
            l.chains,
            l.small,
            m.dissection.stream_kept,
            m.dissection.stream_runs,
            m.dissection.stream_pending,
            m.dissection.plaintext,
            m.dissection.tls_records,
            m.quic_packets,
            m.dissection.scouting,
            m.dissection.packets,
            m.selection,
            m.census.payload_rows,
            m.census.exchange_rows,
            m.census.row_digests,
            m.fields.payload_rows,
            m.fields.exchange_rows,
            m.fields.row_digests,
            m.values,
            m.e2e,
            m.payload_room,
            m.drain,
        );
        s
    }

    /// THE SESSIONS THIS HANDLE HAS SEEN, one row per zid pair.
    ///
    /// # `&self`, for the reason [`Self::census`] is
    ///
    /// Drawing the table must not change what the tap decodes.
    ///
    /// # One emitter
    ///
    /// The document is `wz_capture::session_table_json::session_table_json` over
    /// the handle's own dissection, the same function the container door calls,
    /// so the two halves write byte-identical documents for the same packets. Its
    /// zids, instants and totals are taken as packets arrive, so a retention
    /// ceiling that has discarded a long session's handshake does not take its
    /// identity or its count.
    pub fn session_table(&self) -> String {
        wz_capture::session_table_json::session_table_json(&self.dissection)
    }

    /// THE ROWS OF THE SESSION TABLE THAT MOVED AFTER `after_seq`:
    /// [`wz_capture::session_table_json::session_table_since_json`] over the
    /// handle's dissection, from the memory the handle keeps for it. Each row is
    /// the one [`Self::session_table`] writes, behind its `row_id` and
    /// `change_seq`; `window.through_seq` is the cursor to ask from next, and
    /// `gone` the rows that left the table after the cursor. At a cursor of 0
    /// it writes every row [`Self::session_table`] does, in its order.
    ///
    /// `&mut`, unlike the full door: the memory moves with every call.
    pub fn session_table_since(&mut self, after_seq: u64) -> String {
        wz_capture::session_table_json::session_table_since_json(
            &self.dissection,
            &mut self.session_memory,
            after_seq,
        )
    }

    /// WHAT THIS HANDLE HAS LOST OR DOUBTED: the summary's `health` object and
    /// the count of flows its stream counters are over.
    ///
    /// # `&self`, for the reason [`Self::retention`] is
    ///
    /// The counters are read where they already sit, so asking changes nothing
    /// the next drain returns and a consumer can call it as often as it draws.
    ///
    /// # One emitter, not a second selection of the counters
    ///
    /// The `health` key is [`wz_capture::report::health_json`] over the
    /// handle's own dissection, which is what the container summary renders over
    /// its own: a consumer that reads the summary's health reads this one's with
    /// the same code, and neither can report a figure the other omits.
    pub fn health(&self) -> String {
        wz_capture::report::health_document_json(&self.dissection)
    }

    /// THE FIELD DOCUMENT OF WHAT THIS HANDLE HAS SEEN, each row
    /// carrying the coordinates its record carries.
    ///
    /// # Why this is the join and a second dissection is not
    ///
    /// A consumer that drains records here and reads rows off a capture door
    /// holds TWO dissections of one file, and nothing published joins them:
    /// the records name lists by ids this handle minted, the document names
    /// flows by 5-tuple. On one flow they line up by order; on several, or on
    /// datagram rows, they do not line up at all. Rendered over THIS handle's
    /// dissection with THIS handle's ids, a row and its record share
    /// `(list_id, direction, anchor, batch_index)` by construction — the same
    /// fact R2453 made true of the census.
    ///
    /// # `&mut`, and what that does and does not change
    ///
    /// A list this handle has not drained yet has no id, and a row with no id
    /// cannot join the record a later drain hands out. So the ids are settled
    /// FIRST, by a drain into an empty buffer: every list is reconciled
    /// exactly as a drain reconciles it — minted, replaced, trimmed and
    /// counted — and no record is handed out, so the next real drain returns
    /// what it would have returned anyway, under the same ids. It changes no
    /// decoded message; [`Self::end`] is still the one act that would.
    ///
    /// `capture` is the container this handle was read from, for the datagram
    /// rows: this reader keeps no copy of a pushed packet, so those rows are
    /// re-read from it exactly as the capture doors re-read theirs. An empty
    /// slice renders none of them and says so with `capture_reread: false`.
    /// After [`Self::follow_next`] it is the container the handle follows now,
    /// and a row whose packet was in an earlier container is not re-read.
    pub fn fields_where(
        &mut self,
        capture: &[u8],
        max_messages_shown_per_flow: Option<usize>,
        declarations: Option<&wz_capture::payload_decode::Declarations<'_>>,
        filter: &wz_capture::filter::Filter,
    ) -> Option<String> {
        self.drain(&mut []);
        let ids = HandleIds::of(self);
        let hook = self.progress;
        let ask = |done: u64, total: u64| asked(hook, done, total);
        let progress = hook.map(|_| wz_capture::Progress::new(&ask));
        if let Some(run) = declarations {
            run.lend_buffer(std::mem::take(&mut self.payload_room));
        }
        let document = wz_capture::fields_json::fields_json_where_coordinated_progress(
            &self.dissection,
            capture,
            max_messages_shown_per_flow,
            declarations,
            filter,
            &ids,
            progress.as_ref(),
        );
        if let Some(run) = declarations {
            self.payload_room = run.take_buffer();
        }
        document
    }

    /// THE FIELD DOCUMENT'S ROWS AFTER A CURSOR, and only those: the rows whose
    /// sequence number is greater than `after_seq`.
    ///
    /// # What it is for
    ///
    /// A consumer that holds the rows it has already been given should not be
    /// handed them again. Every row carries a `seq` (see [`Self::fields_where`],
    /// which writes it too), so a caller keeps the `window.through_seq` of the
    /// last answer and passes it back; what comes out is the rows that were
    /// issued since. `0` asks for every row.
    ///
    /// # Nothing is decided differently
    ///
    /// The ids and the row numbers are settled first by the reconciliation a
    /// drain performs, into an empty buffer, exactly as the whole-document door
    /// does, so the next [`Self::drain`] returns what it would have and the
    /// coordinates a row carries are the ones its record carries. The document
    /// is `wz_capture::fields_json::fields_json_since_coordinated`'s, and it is
    /// the whole-document renderer with the rows before the cursor not written;
    /// see that function for the two things it does not take (a selector, a row
    /// cap) and why.
    ///
    /// # Take it at the state the drain was taken at
    ///
    /// [`Self::end`] releases the messages a reassembly gap was holding, so a
    /// document taken before it and records drained after it disagree by
    /// exactly those messages. The rows themselves are not changed by `end`; the
    /// join fails only because the document and the records are two states.
    /// Call this and [`Self::drain`] on the same side of it.
    ///
    /// # `revised`: the rows that moved after they were written
    ///
    /// The handle remembers a digest of every row it writes, for the declaration
    /// text it was asked under (`declarations_text`, which `map` was declared
    /// from), and the document's `revised` lists the rows at or below the cursor
    /// whose text has since changed, each written again whole (see
    /// [`wz_capture::fields_json::FieldsMemory`]). A different declaration text
    /// empties the memory, so a caller asks from `0` after changing it. A capture
    /// that only grew cannot have moved a held row, and the list is empty without
    /// the handle comparing anything.
    pub fn fields_since(
        &mut self,
        capture: &[u8],
        map: Option<&wz_capture::payload::formats::FormatMap<'_>>,
        declarations_text: &str,
        after_seq: u64,
    ) -> Option<String> {
        self.fields_since_windowed(capture, map, declarations_text, after_seq, 0)
    }

    /// [`Self::fields_since`] for at most `max_rows` SEQUENCE NUMBERS after the
    /// cursor, and `0` for no limit (which is [`Self::fields_since`]).
    ///
    /// # What a window is, and what it bounds
    ///
    /// A document of a long capture is as large as the capture, and so is the string
    /// that holds it while it is built. A window covers the numbers
    /// `after_seq + 1 ..= after_seq + max_rows`: the rows in it are written, the
    /// rows past it are not written and not walked, and `window.through_seq` is the
    /// last number covered, which is the cursor for the next window. The string is
    /// as large as the window, whatever the capture.
    ///
    /// It bounds NUMBERS and not rows written: a number can name a row this
    /// document does not write (a datagram row whose second read was declined has a
    /// number and no row), so a window holds at most `max_rows` rows and may hold
    /// fewer. The cursor passes the numbers, so no row is missed or repeated.
    ///
    /// # What a window costs
    ///
    /// The rows past the window are not touched, and the walk is left where the
    /// window ended: the next window, asked from the cursor this one gave, goes on
    /// from there and visits the messages after it. So a call costs the fold and the
    /// writing of the messages in its window, whatever lies before or after, and the
    /// windows of a finished capture, taken in order, visit and write each row once.
    /// The walk begins again only where it must (see
    /// [`wz_capture::fields_json::FieldsMemory`]), and then costs what a first call
    /// costs.
    pub fn fields_since_windowed(
        &mut self,
        capture: &[u8],
        map: Option<&wz_capture::payload::formats::FormatMap<'_>>,
        declarations_text: &str,
        after_seq: u64,
        max_rows: u64,
    ) -> Option<String> {
        self.since_window(
            wz_capture::fields_json::Trees::Written,
            wz_capture::fields_json::fields_json_since_with_heads,
            wz_capture::fields_json::Heads::Every,
            capture,
            map,
            declarations_text,
            after_seq,
            max_rows,
        )
    }

    /// THE ROW-FACTS DOCUMENT: [`Self::fields_since_windowed`]'s rows with their
    /// field trees left out, as CBOR, written into the handle until it is taken.
    ///
    /// # What it is for
    ///
    /// A consumer that lists the rows of a live capture reads what each row says
    /// about its message and never its tree, and asks for one message's tree when
    /// that message is picked. Measured on a capture of 64-byte pushes, the trees
    /// were 74% of a row's bytes and 70% of the call that wrote them; this is the
    /// same rows, from the same walk and the same writer, without them, in the
    /// binary form of the same document (RFC 8949's mapping of its JSON),
    /// written as CBOR by that writer ([`wz_capture::fields_json::fields_cbor_since_judged`])
    /// and not converted from a JSON text: the bytes are the ones the mapping
    /// of that text gives, and the text is never made.
    ///
    /// # Its own memory
    ///
    /// The digests a since-document compares are of the rows it writes, and a row
    /// without its trees is another text, so this door keeps a memory of its own
    /// beside [`Self::fields_since`]'s. A consumer that steps with this door and
    /// asks the other for a picked row's tree leaves each walk where it was.
    ///
    /// # Where the bytes go
    ///
    /// Into the handle, replacing what an earlier call left there, and the length
    /// is returned. [`Self::take_row_facts`] copies them into the caller's buffer
    /// and lets them go. `None` when the progress callback stopped the call: no
    /// document is written and what the handle held is let go too, so a later
    /// take cannot hand out an answer to an earlier question.
    pub fn row_facts_since(
        &mut self,
        capture: &[u8],
        map: Option<&wz_capture::payload::formats::FormatMap<'_>>,
        declarations_text: &str,
        after_seq: u64,
        max_rows: u64,
    ) -> Option<usize> {
        self.row_facts_since_heads(
            capture,
            map,
            declarations_text,
            after_seq,
            max_rows,
            wz_capture::fields_json::Heads::Every,
            wz_capture::numbered_keys::Keys::Text,
        )
    }

    /// [`Self::row_facts_since`], writing the flow heads `heads` says
    /// ([`wz_capture::fields_json::Heads`]). Under `Heads::Every` it is that
    /// door's document, byte for byte; under `Heads::Changed` a flow whose head
    /// reads as the one this door last wrote for its `list_id` is written as
    /// that `list_id`, `"head_unchanged":true`, its rows and their counts.
    ///
    /// The heads held are the ones the consumer was GIVEN: a document left in
    /// the handle and never taken was not, so the next call writes every head.
    /// A stopped call, another declaration text, a cursor below the last
    /// document's ceiling and a move to the next container let them go too.
    ///
    /// Under `Keys::Numbered` the writer writes the document in its
    /// numbered-key form ([`wz_capture::numbered_keys`]) in the same pass. The
    /// memory holds one form: a call in the other form begins it again, as
    /// another declaration text does, so that call writes every head.
    #[allow(clippy::too_many_arguments)]
    pub fn row_facts_since_heads(
        &mut self,
        capture: &[u8],
        map: Option<&wz_capture::payload::formats::FormatMap<'_>>,
        declarations_text: &str,
        after_seq: u64,
        max_rows: u64,
        heads: wz_capture::fields_json::Heads,
        keys: wz_capture::numbered_keys::Keys,
    ) -> Option<usize> {
        if !self.facts_held.is_empty() {
            self.facts_memory.forget_heads();
        }
        self.facts_held = Vec::new();
        let write: SinceWriter<Vec<u8>> = match keys {
            wz_capture::numbered_keys::Keys::Text => {
                wz_capture::fields_json::fields_cbor_since_with_heads
            }
            wz_capture::numbered_keys::Keys::Numbered => {
                wz_capture::fields_json::fields_numbered_cbor_since_with_heads
            }
        };
        self.facts_held = self.since_window(
            wz_capture::fields_json::Trees::Left,
            write,
            heads,
            capture,
            map,
            declarations_text,
            after_seq,
            max_rows,
        )?;
        Some(self.facts_held.len())
    }

    /// Let go of the row-facts document the handle holds, for a call that failed
    /// before it wrote one: a door's error leaves the handle holding none. A
    /// document dropped untaken was never given to the consumer, so the heads it
    /// carried are forgotten as well, as the next call would have.
    pub fn discard_row_facts(&mut self) {
        if !self.facts_held.is_empty() {
            self.facts_memory.forget_heads();
        }
        self.facts_held = Vec::new();
    }

    /// The row-facts document [`Self::row_facts_since`] left in the handle, if
    /// `out` holds it: copied there and let go, and its length returned. `out`
    /// shorter than the document writes nothing and keeps it; the length is
    /// returned either way, and 0 means the handle holds none (a document is
    /// never empty).
    pub fn take_row_facts(&mut self, out: &mut [u8]) -> usize {
        let len = self.facts_held.len();
        if len > 0 && out.len() >= len {
            out[..len].copy_from_slice(&self.facts_held);
            self.facts_held = Vec::new();
        }
        len
    }

    /// The since-document of `trees`' shape for the numbers after `after_seq`, at
    /// most `max_rows` of them, from the memory that shape keeps, in the
    /// encoding `write` writes, with the flow heads `heads` says.
    // Nine: the window's seven, the encoding and the heads, which are the
    // door's own choices and not part of the window it asks for.
    #[allow(clippy::too_many_arguments)]
    fn since_window<D>(
        &mut self,
        trees: wz_capture::fields_json::Trees,
        write: SinceWriter<D>,
        heads: wz_capture::fields_json::Heads,
        capture: &[u8],
        map: Option<&wz_capture::payload::formats::FormatMap<'_>>,
        declarations_text: &str,
        after_seq: u64,
        max_rows: u64,
    ) -> Option<D> {
        self.drain(&mut []);
        let ids = HandleIds::of(self);
        let hook = self.progress;
        let ask = |done: u64, total: u64| asked(hook, done, total);
        let progress = hook.map(|_| wz_capture::Progress::new(&ask));
        // The highest number the handle has issued, and NOT the highest row that
        // was written: a datagram row whose second read was declined has a
        // number and no row, and the cursor has to pass it. A window ends sooner
        // when `max_rows` says so.
        let through_seq = window_through(self.next_seq - 1, after_seq, max_rows);
        // The handle's one judge of the end-to-end frames under this text, which
        // the selection doors read too; brought up to the capture first.
        let judged = match map {
            Some(map) => Some(self.e2e_memory.advance(
                &self.dissection,
                map,
                declarations_text,
                &ids,
                progress.as_ref(),
            )?),
            None => None,
        };
        let memory = match trees {
            wz_capture::fields_json::Trees::Written => &mut self.fields_memory,
            wz_capture::fields_json::Trees::Left => &mut self.facts_memory,
        };
        if let Some(map) = map {
            map.lend_buffer(std::mem::take(&mut self.payload_room));
        }
        let document = write(
            &self.dissection,
            capture,
            map,
            judged.as_ref(),
            declarations_text,
            &ids,
            wz_capture::fields_json::Since {
                after_seq,
                through_seq,
            },
            memory,
            progress.as_ref(),
            heads,
        );
        if let Some(map) = map {
            self.payload_room = map.take_buffer();
        }
        document
    }

    /// What the handle's field memory has done: documents written without
    /// comparing, documents written after comparing every row, and rows written
    /// again. What a test reads instead of a clock.
    pub fn fields_work(&self) -> wz_capture::fields_json::FieldsStats {
        self.fields_memory.stats()
    }

    /// [`Self::fields_work`] for the row-facts door's memory.
    pub fn facts_work(&self) -> wz_capture::fields_json::FieldsStats {
        self.facts_memory.stats()
    }

    /// THE TYPED VALUES OF A FEW PAYLOAD FIELD PATHS, for the records of the
    /// rows numbered after `after_seq` that `filter` picks and a rule of
    /// `declarations` covers: [`wz_capture::field_values`]'s document.
    ///
    /// The rows are numbered as every document of this handle numbers them, so
    /// the `seq` a record carries is the row's in the field document. The walk
    /// is kept between calls for the declarations, the selector (`selector` is its
    /// text) and the paths, so a caller that asks again from the `through_seq` it
    /// was given pays for what arrived since. Callers that ask in turn each need a
    /// walk of their own: [`Self::set_selector_memories`].
    ///
    /// `&mut`, for [`Self::fields_where`]'s reason: the ids are settled first by
    /// the reconciliation a drain performs, handing out no record.
    pub fn field_values_since(
        &mut self,
        declarations: &str,
        selector: &str,
        filter: &wz_capture::filter::Filter,
        paths: &str,
        after_seq: u64,
    ) -> Result<String, wz_capture::field_values::ValuesError> {
        self.field_values_since_windowed(
            declarations,
            selector,
            filter,
            paths.into(),
            wz_capture::value_limit::ValueLimit::NONE,
            after_seq,
            0,
        )
    }

    /// [`Self::field_values_since`] for the records of at most `max_rows`
    /// SEQUENCE NUMBERS after the cursor, and `0` for no limit (which is
    /// [`Self::field_values_since`]).
    ///
    /// The window is [`Self::fields_since_windowed`]'s: the numbers
    /// `after_seq + 1 ..= after_seq + max_rows`, never past the highest number
    /// issued, and `window.through_seq` is its last number, the cursor for the
    /// next window. The records in it are read by the declarations and written;
    /// the records past it are neither, and stay held for the window that covers
    /// them.
    ///
    /// # What it bounds, and what it does not
    ///
    /// It bounds the document, the string that holds it, and the reading of
    /// payloads by the declarations, which is the part of a call that grows with
    /// the records written. It does not bound the selector's walk: that is a fold
    /// in capture order, and the numbers a handle issues follow its lists and not
    /// capture order, so no prefix of the walk ends at a number. The walk takes
    /// every message that arrived, as [`Self::field_values_since`]'s does, and the
    /// payloads it picked past the window are kept until a cursor passes them
    /// ([`Self::memory`] counts them as `values`).
    ///
    /// `questions` is a path list, or questions that each name the key they are
    /// asked about; `limit` is how much of one string or byte string is written,
    /// each value then with its size
    /// ([`wz_capture::value_limit`]).
    // Eight: the ask's six, the window and the handle, each the door's own.
    #[allow(clippy::too_many_arguments)]
    pub fn field_values_since_windowed(
        &mut self,
        declarations: &str,
        selector: &str,
        filter: &wz_capture::filter::Filter,
        questions: wz_capture::field_values::Asked<'_>,
        limit: wz_capture::value_limit::ValueLimit,
        after_seq: u64,
        max_rows: u64,
    ) -> Result<String, wz_capture::field_values::ValuesError> {
        self.drain(&mut []);
        let ids = HandleIds::of(self);
        let hook = self.progress;
        let ask = |done: u64, total: u64| asked(hook, done, total);
        let progress = hook.map(|_| wz_capture::Progress::new(&ask));
        // The highest number the handle has issued, or the window's end when
        // `max_rows` ends it sooner: the cursor to give next.
        let through_seq = window_through(self.next_seq - 1, after_seq, max_rows);
        self.values_memory
            .lend_buffer(std::mem::take(&mut self.payload_room));
        let document = wz_capture::field_values::field_values_since(
            &self.dissection,
            &ids,
            wz_capture::field_values::ValuesAsk {
                declarations,
                selector,
                filter,
                asked: questions,
                limit,
                after_seq,
                through_seq,
            },
            &mut self.values_memory,
            &mut self.e2e_memory,
            progress.as_ref(),
        );
        self.payload_room = self.values_memory.take_buffer();
        document
    }

    /// THE TRANSFERS the declarations `text`, read as `map`, describe that
    /// moved after `after_seq`:
    /// [`wz_capture::transfers_json::transfers_since_json`] over the handle's
    /// dissection and the judge its field documents read. `None` when the
    /// progress callback stopped the walk.
    pub fn transfers_since(
        &mut self,
        map: &wz_capture::payload::formats::FormatMap<'_>,
        text: &str,
        after_seq: u64,
    ) -> Option<String> {
        self.drain(&mut []);
        let ids = HandleIds::of(self);
        let hook = self.progress;
        let ask = |done: u64, total: u64| asked(hook, done, total);
        let progress = hook.map(|_| wz_capture::Progress::new(&ask));
        let _ = self
            .e2e_memory
            .advance(&self.dissection, map, text, &ids, progress.as_ref())?;
        Some(wz_capture::transfers_json::transfers_since_json(
            &self.dissection,
            &ids,
            &self.e2e_memory,
            text,
            after_seq,
            &mut self.transfers_memory,
        ))
    }

    /// What the values door's memory has done: messages folded and walks begun
    /// again. What a test reads instead of a clock.
    pub fn values_work(&self) -> wz_capture::FoldStats {
        self.values_memory.stats()
    }

    /// What the selection since door's memories have done: messages folded, rows
    /// read, and calls that went on or read every row. What a test reads instead
    /// of a clock.
    pub fn selection_work(&self) -> wz_capture::selection_json::SelectionWork {
        self.selection_said.work()
    }

    /// THE SELECTOR'S VERDICT OVER THE ROWS OF THE FIELD DOCUMENT, and
    /// nothing beside it: each row's four coordinates and the word the selector
    /// said, with the ceilings that made the list short.
    ///
    /// # Why this is a method of its own and not a flag on the one above
    ///
    /// The field document renders every row's whole tree, carried state and
    /// session verdicts, and a consumer narrowing a list needs none of them —
    /// measured by that consumer at 58 MB and 1.5 s to read, per chip toggle, on
    /// 25,360 rows. A "no tree" argument would make one document with two
    /// shapes; this is two documents, each with its own revision, which is how
    /// this library already tells a reader which shape it holds.
    ///
    /// # `&mut`, for the reason [`Self::fields_where`] is
    ///
    /// A list not drained yet has no id, and a row without one cannot join the
    /// record a later drain hands out. The ids are settled first, by a drain into
    /// an empty buffer: no record is handed out and no decoded message changes.
    ///
    /// # No capture container
    ///
    /// The field document re-reads each datagram from the container to walk its
    /// tree. The verdict is decided by the record plane and needs no such walk,
    /// so this takes no container and a handle fed by `push` gets datagram
    /// verdicts it cannot get from the field document.
    ///
    /// # Declarations
    ///
    /// `declarations` is what the payload plane reads a sample by, as the field
    /// document reads it. With none, every `e2e` term over a published sample is
    /// `undecided`; under declarations its profile rules decide it.
    pub fn selection(
        &mut self,
        filter: &wz_capture::filter::Filter,
        declarations: Option<&wz_capture::payload::formats::FormatMap<'_>>,
    ) -> String {
        self.drain(&mut []);
        let ids = HandleIds::of(self);
        wz_capture::selection_json::selection_json_where_coordinated(
            &self.dissection,
            filter,
            declarations,
            &ids,
        )
    }

    /// THE PACKETS THAT CARRIED THE ROWS A SELECTOR PICKS, over the rows
    /// [`Self::selection`] writes, with the context a reader needs to read them
    /// again when `context` is set. See
    /// [`wz_capture::selected_packets`] for which packets and why.
    ///
    /// `&mut self` for [`Self::selection`]'s reason: the ids a selector's `flow`
    /// term compares are settled first, by the reconciliation a drain makes.
    pub fn selected_packets(
        &mut self,
        filter: &wz_capture::filter::Filter,
        context: bool,
    ) -> wz_capture::selected_packets::SelectedPackets {
        self.drain(&mut []);
        let ids = HandleIds::of(self);
        wz_capture::selected_packets::selected_packets_coordinated(
            &self.dissection,
            filter,
            &ids,
            context,
        )
    }

    /// THE SELECTOR'S VERDICT OVER THE ROWS AFTER A CURSOR, and the earlier rows
    /// whose word has changed since this handle last said one.
    ///
    /// # Why the handle remembers
    ///
    /// A verdict is the capture's reading of a row at a state, and the state
    /// moves: a selector's `zid` prefix can become ambiguous, a request's outcome
    /// is decided when its final arrives, a keyexpr resolves when its declaration
    /// is decoded. A door that wrote only the new rows would leave every earlier
    /// row at the word it was first given, so the handle keeps the words it said
    /// ([`wz_capture::selection_json::SelectionMemory`]) and writes the rows whose
    /// word differs now as `revised`, with the old word beside the new.
    ///
    /// # The selector
    ///
    /// A memory is for ONE selector, named by its text, and the handle keeps one
    /// memory unless [`Self::set_selector_memories`] says more. A text with no
    /// memory starts one: nothing is revised, and every row after the cursor is
    /// new, so the caller asks from 0 after changing the selector. With one memory
    /// that also empties the previous selector's; with several it does not, and
    /// asking under the earlier selector again continues its words. The text is
    /// compared as given, so a selector that means the same thing in other words
    /// starts a memory too, which costs a full answer and never a wrong one.
    ///
    /// # The declarations
    ///
    /// `declarations` is what the payload plane reads a sample by, with the text it
    /// was declared from, as [`Self::selection`] takes it. A memory is for one
    /// selector under one declaration text: the same selector asked under another
    /// text, or under none, is another memory, kept or given up as another
    /// selector's is.
    ///
    /// The document's `window.continued` says which of the two this call was:
    /// `true` when an earlier call under the selector wrote the memory used, `false`
    /// when this call began it, the first call or the first after the memory was
    /// given up for another selector's. It is the only place a caller holding a
    /// cursor per selector can learn that its words for the rows at or below the
    /// cursor are no longer corrected here.
    ///
    /// # Cost
    ///
    /// The document follows what is new and what moved, and so does the work: the
    /// folds that decide the words are kept per selector and fed what arrived, and
    /// the rows read are the new ones and the requests still open. When a call
    /// must begin again, and what a ceiling's trim does to the words, is
    /// [`wz_capture::selection_json::selection_since_json_coordinated`]'s.
    ///
    /// `&mut`, for [`Self::selection`]'s reason.
    pub fn selection_since(
        &mut self,
        selector: &str,
        filter: &wz_capture::filter::Filter,
        declarations: Option<wz_capture::selection_json::Declared<'_, '_>>,
        after_seq: u64,
    ) -> String {
        self.drain(&mut []);
        let ids = HandleIds::of(self);
        // The highest number the handle has issued: the cursor to give next, as
        // for `fields_since`.
        let through_seq = self.next_seq - 1;
        // The handle's one judge of the end-to-end frames under this text, which
        // the field documents read too, unless the caller handed judgements in.
        let judged = match declarations {
            Some(declared) if declared.judged.is_none() => {
                self.e2e_memory
                    .advance(&self.dissection, declared.map, declared.text, &ids, None)
            }
            _ => None,
        };
        let declarations = declarations.map(|declared| wz_capture::selection_json::Declared {
            judged: declared.judged.or(judged.as_ref()),
            ..declared
        });
        let memory = self
            .selection_said
            .for_selector(selector, declarations.map(|declared| declared.text));
        wz_capture::selection_json::selection_since_json_coordinated(
            &self.dissection,
            filter,
            declarations,
            &ids,
            wz_capture::selection_json::SelectionWindow {
                after_seq,
                through_seq,
            },
            memory,
        )
    }

    /// KEEP THE MEMORIES OF UP TO `n` SELECTORS AT ONCE, for the census and for
    /// [`Self::selection_since`], and of `n` askers of
    /// [`Self::field_values_since`], and return the number in effect: `n` held to
    /// `1..=`[`wz_capture::MAX_SELECTOR_MEMORIES`].
    ///
    /// # Why
    ///
    /// A fold is a fact about ONE selector, so a handle that kept one memory threw
    /// it away every time the caller changed selector, and a caller that
    /// alternates between two paid the whole walk on every call. With `n`
    /// memories each selector continues its own folds, and the selector asked
    /// least recently gives its place up when more than `n` are in use.
    ///
    /// # The default is one, and nothing else changes
    ///
    /// A handle keeps one memory until this is called, which is what it did before
    /// it existed: another selector starts the memory again. The documents are the
    /// same bytes at any `n`; a memory only decides how much of the walk is done
    /// again.
    ///
    /// # Cost
    ///
    /// A memory is the folded tables of its selector, not a copy of the capture.
    /// How large that is depends on the capture and has not been measured here.
    ///
    /// Lowering `n` gives up the least recently used memories at once. `&mut`,
    /// for [`Self::selection_since`]'s reason.
    pub fn set_selector_memories(&mut self, n: usize) -> usize {
        let census = self
            .census_memory
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_selector_memories(n);
        let selection = self.selection_said.set_capacity(n);
        let values = self.values_memory.set_capacity(n);
        debug_assert!(
            census == selection && census == values,
            "every memory holds to the same bounds"
        );
        census
    }

    /// R2453 (open-debt item 700) — THE FEED ENDED: spend the patience that a
    /// capture's last packet spends.
    ///
    /// # Why a live handle needs this at all
    ///
    /// A file ends, so the reader that opens one knows when to stop waiting for
    /// a segment that never came; `Dissection::finish` is where every capture
    /// door spends that. A tap does not end, so this handle never spends it,
    /// and until this round there was no way to say the feed was over.
    ///
    /// MEASURED, on a capture whose last act is an unfilled gap: the census of
    /// the same bytes reports 32 walked records before this call and 94 after
    /// it. The bytes BEHIND a hole decode only once the hole is given up on, so
    /// a consumer replaying a finite capture through the live door read a SHORT
    /// document and had no way to reach the one the capture doors give for the
    /// same bytes. That is the seam item 700 is about, in the one case a
    /// regression can hold still.
    ///
    /// # It does not close the handle, and feeding may continue
    ///
    /// [`Self::from_capture`] has called this since R2373 and then leaves the
    /// handle followable, so "ended" here means the patience is spent and not
    /// that the handle is done. A tap that goes quiet and then speaks again is
    /// the ordinary case, and the cost of having said so is that a gap which a
    /// late retransmission would have filled is already a discontinuity —
    /// which is the same trade a file's end makes, made deliberately.
    ///
    /// Releasing the handle is still [`crate::wz_dissect_live_close`]'s job.
    pub fn end(&mut self) {
        self.dissection.finish();
        // The end can hand the TLS walk the records a held gap kept back, and
        // it settles each QUIC flow's key finding as the file pass leaves it.
        self.keys.end(&mut self.dissection);
    }

    /// The lists this handle is currently tracking a watermark for. Used by the
    /// tests that assert the map does not grow without bound.
    #[cfg(test)]
    pub fn tracked_lists(&self) -> usize {
        self.marks.len()
    }

    /// The dissection itself, for a test that wants to assert against the
    /// engine rather than against the records.
    #[cfg(test)]
    pub fn dissection(&self) -> &Dissection {
        &self.dissection
    }
}

/// One message, projected into the record a C consumer receives.
///
/// Read off the message's head, which its list keeps for every message it
/// holds: draining decodes nothing (open-debt item 924,
/// `docs/dissect-row-index.md`, D2).
fn record_of(
    frame: &RowHead,
    flow_id: u64,
    list_id: u64,
    origin: MessageListOrigin,
) -> WzDissectRecord {
    let mut flags = 0u32;
    if frame.exceeds_negotiated_batch {
        flags |= FLAG_EXCEEDS_NEGOTIATED_BATCH;
    }
    if frame.inadmissible_on_link {
        flags |= FLAG_INADMISSIBLE_ON_LINK;
    }
    if frame.after_resync {
        flags |= FLAG_AFTER_RESYNC;
    }
    WzDissectRecord {
        ts_ns: match frame.observed_at_ns {
            // The instant of the packet that carried the message's first
            // byte, to the nanosecond the caller's clock gave it. It is the
            // same figure the retention document's `oldest_ts_ns` and a flow's
            // `halves[*].last_seen_ts_ns` are read from, so the three compare
            // directly.
            Some(ns) => ns,
            None => NO_TIMESTAMP,
        },
        flow_id,
        list_id,
        anchor: frame.stream_offset as u64,
        unit_len: frame.unit_len as u64,
        batch_index: frame.batch_index as u32,
        unit_offset: frame.unit_offset as u32,
        direction: match frame.direction {
            Direction::A => 0,
            Direction::B => 1,
        },
        // R2206 (open-debt item 561) — off the FRAME. It used to be handed in
        // from the enumeration that walks the message lists, which decided the
        // space by a hand-written match with nothing joining it to the caller
        // that chose the coordinate. That is what published a capture packet
        // index under WZ_DISSECT_ANCHOR_STREAM_BYTES for a serial line: the
        // header's own argument for this field is that the two cannot be told
        // apart by looking, so a consumer switching on it was told to add byte
        // spans to a packet index.
        anchor_space: match AnchorSpace::from(frame.offset_space) {
            AnchorSpace::PacketIndex => 0,
            AnchorSpace::StreamBytes => 1,
        },
        origin: origin_code(origin),
        // The kind lives on the variant (`InboundFrame::kind_code`) so that a
        // message kind added upstream fails that match rather than silently
        // taking a default here; the head carries it, with the UNDECODABLE
        // code for a message that did not decode.
        kind: frame.kind,
        flags,
    }
}

/// This handle's list ids, in the shape the field renderer asks for them.
///
/// A snapshot taken after the ids were settled, keyed the way the renderer
/// keys lists: by position in `Dissection::message_lists_with_origin`, which is
/// the enumeration the marks were minted from, and by flow for a scouting list.
///
/// The row sequence numbers ride in the same snapshot, so the id a row is joined
/// on and the sequence number it carries are read from ONE state of the handle.
struct HandleIds {
    lists: Vec<Option<ListNumbers>>,
    scouting: BTreeMap<FlowKey, ListNumbers>,
    /// The number the first packet of the container the handle follows takes:
    /// `0` until [`LiveDissection::follow_next`] moved it on.
    first_packet: usize,
}

/// One list's id and the row sequence numbers of the messages it still holds.
struct ListNumbers {
    list_id: u64,
    runs: Vec<SeqRun>,
}

impl ListNumbers {
    fn of(mark: &Mark) -> Self {
        Self {
            list_id: mark.list_id,
            runs: mark.runs.iter().copied().collect(),
        }
    }
}

impl HandleIds {
    fn of(handle: &LiveDissection) -> Self {
        Self {
            lists: handle
                .dissection
                .message_lists_with_origin()
                .map(|(flow, origin, _)| handle.marks.get(&(flow, origin)).map(ListNumbers::of))
                .collect(),
            scouting: handle
                .scouting_marks
                .iter()
                .map(|(flow, mark)| (*flow, ListNumbers::of(mark)))
                .collect(),
            first_packet: handle.cursor.first_packet(),
        }
    }
}

impl wz_capture::fields_json::RowCoordinates for HandleIds {
    fn container_first_packet(&self) -> usize {
        self.first_packet
    }

    fn list_id(&self, list: usize) -> Option<u64> {
        self.lists.get(list)?.as_ref().map(|n| n.list_id)
    }

    fn scouting_list_id(&self, flow: &FlowKey) -> Option<u64> {
        self.scouting.get(flow).map(|n| n.list_id)
    }

    fn row_seq(&self, list: usize, produced: u64) -> Option<u64> {
        seq_in_runs(&self.lists.get(list)?.as_ref()?.runs, produced)
    }

    fn scouting_row_seq(&self, flow: &FlowKey, produced: u64) -> Option<u64> {
        seq_in_runs(&self.scouting.get(flow)?.runs, produced)
    }

    /// How many rows this handle still holds: the lengths of the runs of every list,
    /// summed in place, with no list of ranges made or sorted. The runs of two lists
    /// never share a number, so the sum is the size of the merged ranges.
    fn held_row_count(&self) -> Option<u64> {
        Some(
            self.lists
                .iter()
                .flatten()
                .flat_map(|numbers| numbers.runs.iter())
                .chain(
                    self.scouting
                        .values()
                        .flat_map(|numbers| numbers.runs.iter()),
                )
                .map(|run| run.len)
                .sum(),
        )
    }

    /// The rows still held among the numbers of a window, summed over the runs in
    /// place for [`Self::held_row_count`]'s reasons.
    fn held_rows_between(&self, after: u64, through: u64) -> Option<u64> {
        let within = |runs: &[SeqRun]| -> u64 {
            runs.iter()
                .filter(|run| run.len > 0)
                .map(|run| {
                    let last = run.first_seq + run.len - 1;
                    wz_capture::fields_json::numbers_between(run.first_seq, last, after, through)
                })
                .sum()
        };
        let messages: u64 = self.lists.iter().flatten().map(|n| within(&n.runs)).sum();
        let scouting: u64 = self.scouting.values().map(|n| within(&n.runs)).sum();
        Some(messages + scouting)
    }

    /// The numbers of the rows this handle still holds: the runs of every list,
    /// which a front trim has already cut down to what is held, merged into
    /// ascending ranges.
    fn held_seq_ranges(&self) -> Option<Vec<(u64, u64)>> {
        let mut ranges: Vec<(u64, u64)> = self
            .lists
            .iter()
            .flatten()
            .flat_map(|numbers| numbers.runs.iter())
            .chain(
                self.scouting
                    .values()
                    .flat_map(|numbers| numbers.runs.iter()),
            )
            .filter(|run| run.len > 0)
            .map(|run| (run.first_seq, run.first_seq + run.len - 1))
            .collect();
        ranges.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
        for (first, last) in ranges {
            match merged.last_mut() {
                Some((_, held_last)) if first <= held_last.saturating_add(1) => {
                    *held_last = (*held_last).max(last);
                }
                _ => merged.push((first, last)),
            }
        }
        Some(merged)
    }
}

/// A watermark for a list this handle has not tracked before, on the shared
/// id counter.
fn fresh_mark(next_id: &mut u64, born: Option<u64>) -> Mark {
    let id = *next_id;
    *next_id += 1;
    Mark {
        drained: 0,
        seen: 0,
        list_id: id,
        numbered: 0,
        born,
        runs: VecDeque::new(),
    }
}

/// Give the messages of one list that this handle has not numbered yet their row
/// sequence numbers, and forget the numbers of messages that are gone.
///
/// Called from [`advance`], so every walk that settles a list's ids settles its
/// row numbers with the same call: the field document, the selection document
/// and a drain all reconcile first, and none of them can render a row this
/// handle has not numbered.
///
/// A message trimmed away BEFORE it was ever numbered is skipped and takes no
/// number: it was never issued, and it is already counted as lost. That leaves a
/// gap in the numbers, which a cursor passes without harm — the numbers are
/// unique and increasing, not dense.
fn number_new_rows(mark: &mut Mark, produced: u64, first_held: u64, next_seq: &mut u64) {
    // Forget what a front trim took, cutting a run that straddles the edge.
    while let Some(front) = mark.runs.front_mut() {
        let end = front.first_produced + front.len;
        if end <= first_held {
            mark.runs.pop_front();
        } else {
            if front.first_produced < first_held {
                let cut = first_held - front.first_produced;
                front.first_produced += cut;
                front.first_seq += cut;
                front.len -= cut;
            }
            break;
        }
    }

    let from = mark.numbered.max(first_held);
    if produced > from {
        let len = produced - from;
        let first_seq = *next_seq;
        *next_seq += len;
        match mark.runs.back_mut() {
            // The new stretch continues the last run in BOTH spaces, so it is the
            // same run and not one more.
            Some(back)
                if back.first_produced + back.len == from
                    && back.first_seq + back.len == first_seq =>
            {
                back.len += len;
            }
            _ => mark.runs.push_back(SeqRun {
                first_produced: from,
                first_seq,
                len,
            }),
        }
    }
    mark.numbered = mark.numbered.max(produced);
}

/// Bring one list's watermark up to what the list now holds, and return the
/// produced-index of the OLDEST message still in it.
///
/// ONE function for both kinds of list. It was the body of the
/// message-list loop in [`LiveDissection::drain`]; the scouting lists need the
/// same three rules, and a second copy of them is the copy that drifts.
fn advance(
    mark: &mut Mark,
    produced: u64,
    held: u64,
    born: Option<u64>,
    next_id: &mut u64,
    next_seq: &mut u64,
    lost: &mut u64,
) -> u64 {
    // Everything below this produced-index has been trimmed away.
    let first_held = produced - held;

    // A `produced` that went BACKWARDS is not this list any more: the flow was
    // evicted and another opened under the same key, so the successor's
    // counter starts again. What the predecessor still owed is owed by nobody
    // now. A successor whose counter had already passed the predecessor's by
    // the time this walk came is told by its birth instead.
    //
    // The COORDINATE SPACE restarts with it, so the successor gets a fresh
    // `list_id`. Inheriting the predecessor's would tell a consumer that byte 0
    // of a new stream is comparable with byte 0 of one that has gone, which is
    // the merge this field exists to stop.
    if produced < mark.seen || born != mark.born {
        *lost += mark.seen - mark.drained;
        mark.born = born;
        mark.drained = 0;
        mark.seen = 0;
        mark.list_id = *next_id;
        *next_id += 1;
        // The successor's messages are new rows: the predecessor's numbers name
        // messages that are gone, and its produced-indices mean nothing in the
        // successor's counter. The NUMBERS already issued are not reused —
        // `next_seq` only ever moves forward.
        mark.numbered = 0;
        mark.runs.clear();
    }

    // Messages a ceiling discarded before this consumer reached them. Counted,
    // then stepped over -- they are not in the list to hand out, and pretending
    // the watermark is still valid would make the NEXT record come out under
    // the wrong produced-index.
    if mark.drained < first_held {
        *lost += first_held - mark.drained;
        mark.drained = first_held;
    }
    mark.seen = produced;
    number_new_rows(mark, produced, first_held, next_seq);
    first_held
}

/// One scouting message, projected into the SAME record.
///
/// Every field keeps the meaning it has for a transport datagram, because a
/// consumer reads them by one rule: the anchor is the packet index
/// (`WZ_DISSECT_ANCHOR_PACKET`), the unit is the whole datagram — a scouting
/// message is never batched, so `batch_index` and `unit_offset` are zero — and
/// the kind is `ScoutingFrame::kind_code`, in the one kind space. `flags` is
/// zero: each flag is a verdict about a SESSION (a negotiated batch, a link's
/// admissible messages, a resync of framing), and a scouting message has none.
fn record_of_scouting(datagram: &ScoutingDatagram, flow_id: u64, list_id: u64) -> WzDissectRecord {
    WzDissectRecord {
        ts_ns: match datagram.observed_at_ns {
            Some(ns) => ns,
            None => NO_TIMESTAMP,
        },
        flow_id,
        list_id,
        anchor: datagram.packet_index as u64,
        unit_len: datagram.unit_len as u64,
        batch_index: 0,
        unit_offset: 0,
        direction: match datagram.direction {
            Direction::A => 0,
            Direction::B => 1,
        },
        anchor_space: 0,
        origin: ORIGIN_SCOUTING,
        kind: match &datagram.frame {
            Ok(f) => f.kind_code(),
            Err(_) => KIND_UNDECODABLE,
        },
        flags: 0,
    }
}

/// The row sequence numbering, graded on its own bookkeeping.
///
/// These take `number_new_rows` and `advance` directly, with no capture, because
/// the properties are arithmetic on two counters and a fixture that reached them
/// through a dissection would only add the ways a dissection can be wrong.
#[cfg(test)]
mod numbering_tests {
    use super::*;

    fn a_mark() -> Mark {
        fresh_mark(&mut 0, None)
    }

    fn runs_of(mark: &Mark) -> Vec<SeqRun> {
        mark.runs.iter().copied().collect()
    }

    /// The number of each produced-index in `range`, as a consumer's row lookup
    /// would ask for them.
    fn numbers(mark: &Mark, range: core::ops::Range<u64>) -> Vec<Option<u64>> {
        let runs = runs_of(mark);
        range.map(|p| seq_in_runs(&runs, p)).collect()
    }

    /// A window covers at most `max_rows` numbers after the cursor and never
    /// passes the highest number issued; `0` is no limit, and a cursor at or
    /// past the end gives the end back.
    #[test]
    fn a_window_ends_at_its_width_or_at_the_last_number_issued() {
        assert_eq!(window_through(10, 0, 0), 10, "no limit");
        assert_eq!(window_through(10, 0, 3), 3, "the width ends it");
        assert_eq!(window_through(10, 8, 3), 10, "the last number ends it");
        assert_eq!(window_through(10, 10, 3), 10, "nothing past the end");
        assert_eq!(window_through(10, u64::MAX - 1, 5), 10, "no overflow");
    }

    #[test]
    fn a_first_walk_numbers_from_the_counter_as_one_run() {
        let mut mark = a_mark();
        let mut next = 1;
        number_new_rows(&mut mark, 3, 0, &mut next);
        assert_eq!(
            runs_of(&mark),
            vec![SeqRun {
                first_produced: 0,
                first_seq: 1,
                len: 3
            }]
        );
        assert_eq!(next, 4, "the counter moved by exactly the rows numbered");
        assert_eq!(numbers(&mark, 0..4), vec![Some(1), Some(2), Some(3), None]);
    }

    /// Two lists share one counter, so a list's numbers are NOT its produced-index
    /// plus a constant. A single offset per list would give the fourth message of
    /// A the number of the first message of B.
    #[test]
    fn interleaved_lists_each_keep_their_own_exact_numbers() {
        let (mut a, mut b) = (a_mark(), a_mark());
        let mut next = 1;
        number_new_rows(&mut a, 3, 0, &mut next); // A: 1,2,3
        number_new_rows(&mut b, 2, 0, &mut next); // B: 4,5
        number_new_rows(&mut a, 5, 0, &mut next); // A: 6,7
        assert_eq!(
            numbers(&a, 0..5),
            vec![Some(1), Some(2), Some(3), Some(6), Some(7)]
        );
        assert_eq!(numbers(&b, 0..2), vec![Some(4), Some(5)]);
        assert_eq!(
            runs_of(&a).len(),
            2,
            "a stretch that does not continue the last run in the NUMBERS is a run of its own"
        );
        // A stretch that does continue it joins it, so one busy list is one run.
        number_new_rows(&mut a, 6, 0, &mut next); // A: 8
        assert_eq!(
            runs_of(&a).len(),
            2,
            "8 continues 6 and 7: still two runs, not three"
        );
        assert_eq!(numbers(&a, 3..6), vec![Some(6), Some(7), Some(8)]);
    }

    #[test]
    fn walking_twice_numbers_nothing_twice() {
        let mut mark = a_mark();
        let mut next = 1;
        number_new_rows(&mut mark, 4, 0, &mut next);
        let before = (runs_of(&mark), next);
        number_new_rows(&mut mark, 4, 0, &mut next);
        assert_eq!((runs_of(&mark), next), before);
    }

    #[test]
    fn a_front_trim_cuts_the_run_and_keeps_the_numbers_of_what_is_left() {
        let mut mark = a_mark();
        let mut next = 1;
        number_new_rows(&mut mark, 5, 0, &mut next); // 1..=5
        number_new_rows(&mut mark, 5, 2, &mut next); // the two oldest are trimmed
        assert_eq!(
            numbers(&mark, 0..5),
            vec![None, None, Some(3), Some(4), Some(5)],
            "what is left keeps the number it was issued under"
        );
        number_new_rows(&mut mark, 5, 5, &mut next);
        assert!(
            runs_of(&mark).is_empty(),
            "nothing held, nothing remembered"
        );
        assert_eq!(next, 6, "and a trim issues no number");
    }

    /// A message the ceiling took before this handle ever looked was never issued,
    /// so it takes no number: the numbers are unique and increasing, not dense.
    #[test]
    fn a_message_trimmed_before_it_was_numbered_takes_no_number() {
        let mut mark = a_mark();
        let mut next = 1;
        number_new_rows(&mut mark, 5, 3, &mut next);
        assert_eq!(
            numbers(&mark, 0..5),
            vec![None, None, None, Some(1), Some(2)]
        );
        assert_eq!(next, 3);
    }

    /// A list replaced under the same key whose counter had already passed its
    /// predecessor's when the walk came is told by its birth: a new id, its
    /// messages new rows, and what the predecessor still owed counted lost. The
    /// same birth at the next walk is the same list.
    #[test]
    fn a_replaced_list_is_told_by_its_birth_when_its_counter_caught_up() {
        let (mut next_id, mut next_seq, mut lost) = (0, 1, 0);
        let mut mark = fresh_mark(&mut next_id, Some(1));
        advance(
            &mut mark,
            2,
            2,
            Some(1),
            &mut next_id,
            &mut next_seq,
            &mut lost,
        );
        mark.drained = 1;
        let first_id = mark.list_id;
        advance(
            &mut mark,
            3,
            3,
            Some(7),
            &mut next_id,
            &mut next_seq,
            &mut lost,
        );
        assert_ne!(mark.list_id, first_id, "another instance is another list");
        assert_eq!(lost, 1, "the predecessor still owed one record");
        assert_eq!(
            numbers(&mark, 0..3),
            vec![Some(3), Some(4), Some(5)],
            "every message of the successor is a new row"
        );
        let second_id = mark.list_id;
        advance(
            &mut mark,
            4,
            4,
            Some(7),
            &mut next_id,
            &mut next_seq,
            &mut lost,
        );
        assert_eq!(mark.list_id, second_id, "the same instance keeps its id");
        assert_eq!(lost, 1);
    }

    /// A list replaced under the same key restarts its produced counter, and its
    /// messages are new rows. The numbers already issued are not reused.
    #[test]
    fn a_replaced_list_is_numbered_afresh_and_no_number_is_reused() {
        let (mut next_id, mut next_seq, mut lost) = (0, 1, 0);
        let mut mark = fresh_mark(&mut next_id, None);
        advance(
            &mut mark,
            5,
            5,
            None,
            &mut next_id,
            &mut next_seq,
            &mut lost,
        );
        let first_id = mark.list_id;
        assert_eq!(numbers(&mark, 0..5), (1..=5).map(Some).collect::<Vec<_>>());

        // The counter went BACKWARDS: another list opened under the same key.
        advance(
            &mut mark,
            2,
            2,
            None,
            &mut next_id,
            &mut next_seq,
            &mut lost,
        );
        assert_ne!(mark.list_id, first_id, "a new coordinate space");
        assert_eq!(
            numbers(&mark, 0..2),
            vec![Some(6), Some(7)],
            "the successor's rows continue the counter; 1 and 2 are not handed out again"
        );
        assert_eq!(numbers(&mark, 2..5), vec![None, None, None]);
        // And the predecessor's runs are GONE, not shadowed. A lookup asks only
        // the last run that starts at or below an index, so a stale run left
        // behind answers every question correctly by accident while it holds
        // memory for messages that no longer exist and breaks the ordering the
        // lookup relies on; the list of runs is what has to be asserted.
        assert_eq!(
            runs_of(&mark),
            vec![SeqRun {
                first_produced: 0,
                first_seq: 6,
                len: 2
            }],
            "only the successor's run remains"
        );
    }
}

#[cfg(test)]
mod container_starts_tests {
    use super::ContainerStarts;

    /// The table answers a container's first packet by its number, a release
    /// moves the front past the containers released and no further, a release
    /// at or under the last one changes nothing, and the container followed
    /// now stays whatever number a release is handed.
    #[test]
    fn a_release_moves_the_front_by_the_containers_released() {
        let mut starts = ContainerStarts::new();
        assert_eq!(starts.first_packet(0), Some(0));
        assert_eq!(starts.first_packet(1), None, "not begun");
        starts.push(4);
        starts.push(7);
        assert_eq!(starts.first_packet(2), Some(7));

        starts.release_below(2);
        assert_eq!(starts.released(), 2);
        assert_eq!(starts.first_packet(1), None, "released");
        assert_eq!(starts.first_packet(2), Some(7));

        starts.release_below(1);
        assert_eq!(starts.released(), 2, "a release under the last one");
        starts.release_below(9);
        assert_eq!(starts.released(), 2, "the container followed now stays");
        assert_eq!(starts.first_packet(2), Some(7));

        starts.push(12);
        starts.release_below(3);
        assert_eq!(starts.released(), 3);
        assert_eq!(starts.first_packet(3), Some(12));
    }
}
