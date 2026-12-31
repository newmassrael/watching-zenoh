// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! INSTANCE KEYS: which instance of a message a sample is, read from fields of
//! its payload.
//!
//! A message is published on one key expression whatever its instance, so the
//! key expression cannot say which instance a sample is: fields of the payload
//! do. A [`Keyer`] names up to the build's `INSTANCE_KEY_FIELDS` such fields of
//! one message (an integer, an enumeration or a string, read by the schema
//! through [`crate::proto_decode`]) and the values each may take. The INSTANCE
//! INDEX of a sample is the position of its field values in the product of
//! those lists, row-major: with lists of lengths `n0, n1, ...` and positions
//! `p0, p1, ...`, the index is `((p0 * n1) + p1) * n2 + ...`, so the last field
//! varies fastest. It is never on the wire.
//!
//! The lists are a node's own, per direction: a publisher states the values it
//! sends, a subscriber the values it receives, and each makes its own keyer, so
//! the same sample may have one index at its publisher and another at a
//! subscriber. Which values each node lists is the deployment's catalogue, not
//! this module's.
//!
//! # What is not an instance
//!
//! A sample is DROPPED, counted by reason ([`Counts`]) and never judged when
//!
//! * its payload is not a message of the schema ([`Refusal::Undecodable`]);
//! * a key field that has presence (a proto2 field, a proto3 `optional`, a
//!   member of a oneof, a field of a message field that is absent) is not in it
//!   ([`Refusal::Absent`]). A field without presence that is not on the wire
//!   reads as its default, 0 or the empty string, as every protobuf reader reads
//!   it;
//! * a value is in no list ([`Refusal::NotListed`]).
//!
//! The drops are reported at a bounded rate: the first drop after a quiet
//! interval carries a [`Report`] of how many were dropped since the last one,
//! and [`Keyer::flush`] gives the report of drops still held once the interval
//! has passed. Where the report goes (an event of the node's log, a counter the
//! program reads) is the caller's.
//!
//! # Per-instance state
//!
//! The index is the STREAM of the end-to-end protection: the receiver's stream
//! ([`judge`]) and the sender's counter stream ([`protect`]), so each instance
//! is judged and counted apart. A receiver that keeps its streams per sender is
//! refused: an instance and a sender are two ways to name one stream, and a
//! message has one of them. The last value of each instance is kept in storage
//! the caller gives ([`LastValues`]).
//!
//! # The description
//!
//! A JSON document, read by the workspace's reader as a frame profile is:
//!
//! ```text
//! {
//!   "message": "pkg.Reading",
//!   "fields": [
//!     {"path": "zone", "values": [3, 7, {"range": [20, 22]}]},
//!     {"path": "place.side", "values": [1, 2]},
//!   ],
//!   "report_interval_ms": 1000
//! }
//! ```
//!
//! `message` is the full name of the payload's message. A `path` names a field
//! by its name, and a field inside a message field by the holder's name, a
//! dot and its own. An integer or enumeration field's values are integers
//! (decimal or `0x` hex, an enumeration by its number) or inclusive ranges, and
//! each must fit the field's type; a string field's values are strings. A value
//! listed twice is refused. `report_interval_ms` is how long the reports of
//! drops are apart, [`DEFAULT_REPORT_INTERVAL_MS`] when it is not stated and
//! every drop when it is 0.

use alloc::vec::Vec;
use core::fmt;

use wz_app_schema::key_plan::{KeyField, KeyPlan};
pub use wz_app_schema::key_plan::{KeyValue, Limits, NewError, DEFAULT_REPORT_INTERVAL_MS};
use wz_session_core::bounded::heap_rows;
use wz_session_core::instance_admission::{admit, Admission};
use wz_session_core::put_pieces;
use wz_session_core::text_out::{show, PieceOut, Pieces};

use crate::e2e_receiver::{ReceiveError, Receiver, Status, Verdict};
use crate::e2e_stream_sender::{Protected, SendError, StreamSender, Written};
use crate::proto_decode::{AtPath, Item, SchemaMessage, SchemaSet};
#[cfg(feature = "proto-text")]
use crate::proto_schema::ProtoFile;
use crate::proto_types::LinkedTypes;

/// Why a sample has no instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The payload is not a message of the schema, or the frame is shorter
    /// than the header in front of it.
    Undecodable,
    /// The key field at this position of the description has presence and is
    /// not in the payload.
    Absent {
        /// The key field, in the order the description lists them.
        field: usize,
    },
    /// The value of the key field at this position is in no list.
    NotListed {
        /// The key field, in the order the description lists them.
        field: usize,
    },
}

wz_session_core::nested_pieces!(Refusal);

impl Pieces for Refusal {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Undecodable => out.put("the payload is not a message of the schema"),
            Self::Absent { field } => {
                put_pieces!(out, "key field ", field, " is not in the payload")
            }
            Self::NotListed { field } => {
                put_pieces!(out, "the value of key field ", field, " is not listed")
            }
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// How many drops a report covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// The drops since the last report, the one that carries it included.
    pub dropped: u64,
    /// Why the latest of them was dropped.
    pub latest: Refusal,
}

/// A sample that was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    /// Why.
    pub refusal: Refusal,
    /// The report this drop is the one to carry, when one is due.
    pub report: Option<Report>,
}

/// How many samples were dropped, by reason. Each saturates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Payloads that are not a message of the schema.
    pub undecodable: u64,
    /// Payloads without a key field that has presence.
    pub absent: u64,
    /// Payloads whose values are in no list.
    pub not_listed: u64,
}

/// The bytes a keyer keeps for each of its key fields, the field's numbers and listed values
/// beside it. A report of memory counts it for each field `INSTANCE_KEY_FIELDS` lends a keyer.
pub const KEY_FIELD_BYTES: usize = core::mem::size_of::<KeyField>();

/// The bytes [`LastValues`] keeps for each instance, the length of its last value; the value itself
/// is in the caller's storage. A report of memory counts it for each instance
/// `INSTANCES_PER_MESSAGE` lends a keyer.
pub const INSTANCE_BYTES: usize = core::mem::size_of::<Option<usize>>();

/// The instance index of one message's samples, read from fields of the
/// payload.
#[derive(Debug)]
pub struct Keyer {
    schema: SchemaSet,
    plan: KeyPlan,
    counts: Counts,
    /// The drops since the last report.
    pending: u64,
    /// Why the latest drop was; `None` before the first.
    latest: Option<Refusal>,
    /// When the last report was given; `None` before the first.
    last_report_ms: Option<u64>,
}

impl Keyer {
    /// A keyer of the message the description names, over the schema in
    /// `files` (every file is read, each with what it imports), within the
    /// build's `limits`.
    ///
    /// # Errors
    ///
    /// The schema's diagnostic, the description's refusal at its path, or a
    /// limit the description exceeds.
    #[cfg(feature = "proto-text")]
    pub fn new(
        files: &[ProtoFile<'_>],
        description: &str,
        limits: Limits,
    ) -> Result<Self, NewError> {
        let schema = SchemaSet::read(files).map_err(NewError::Schema)?;
        Self::with_schema(schema, description, limits)
    }

    /// A keyer of the message the description names, over a schema already read
    /// (from `.proto` text, or from the descriptor `protoc` compiled it into),
    /// within the build's `limits`.
    ///
    /// # Errors
    ///
    /// The description's refusal at its path, or a limit the description
    /// exceeds.
    pub fn with_schema(
        schema: SchemaSet,
        description: &str,
        limits: Limits,
    ) -> Result<Self, NewError> {
        let (messages, enums) = (schema.linked_messages(), schema.linked_enums());
        let plan = KeyPlan::read(messages, enums, description, limits)?;
        Ok(Self {
            schema,
            plan,
            counts: Counts::default(),
            pending: 0,
            latest: None,
            last_report_ms: None,
        })
    }

    /// How many instances the lists make.
    pub fn instances(&self) -> usize {
        self.plan.instances
    }

    /// How many key fields it reads.
    pub fn fields(&self) -> usize {
        self.plan.fields.len()
    }

    /// The full name of the message it reads.
    pub fn message_name(&self) -> &str {
        self.schema.message_name(SchemaMessage(self.plan.message))
    }

    /// How long its reports of drops are apart.
    pub fn report_interval_ms(&self) -> u64 {
        self.plan.report_interval_ms
    }

    /// The samples dropped so far.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// The values of the key fields an instance stands for, in the order the
    /// description lists the fields; `None` for an index past the last.
    pub fn values_of(&self, instance: usize) -> Option<Vec<&KeyValue>> {
        if instance >= self.plan.instances {
            return None;
        }
        let mut rest = instance;
        let mut out: Vec<&KeyValue> = Vec::with_capacity(self.plan.fields.len());
        for field in self.plan.fields.iter().rev() {
            let n = field.values.len();
            out.push(&field.values[rest % n]);
            rest /= n;
        }
        out.reverse();
        Some(out)
    }

    /// The instance `payload` is, without counting anything.
    ///
    /// # Errors
    ///
    /// Why it is none.
    pub fn instance_of(&self, payload: &[u8]) -> Result<usize, Refusal> {
        let message = SchemaMessage(self.plan.message);
        let mut index = 0usize;
        for (i, field) in self.plan.fields.iter().enumerate() {
            // Each read walks the whole payload and refuses it as a listing of it would, so the
            // first refuses a payload that is no message before any field is judged, and a key is
            // read where it lies, with nothing allocated.
            let at = self
                .schema
                .read_path(message, payload, &field.numbers)
                .map_err(|_| Refusal::Undecodable)?;
            let position = match at {
                AtPath::Found(value) => position(&field.values, value),
                AtPath::LeafMissing if !field.presence => field.default,
                AtPath::LeafMissing | AtPath::HolderMissing => {
                    return Err(Refusal::Absent { field: i })
                }
            };
            let Some(position) = position else {
                return Err(Refusal::NotListed { field: i });
            };
            index = index * field.values.len() + position;
        }
        Ok(index)
    }

    /// The instance `payload` is, received or about to be sent at `now_ms`; a
    /// payload that is none is counted, and carries the report when one is due.
    ///
    /// # Errors
    ///
    /// The drop.
    pub fn index(&mut self, payload: &[u8], now_ms: u64) -> Result<usize, Dropped> {
        self.instance_of(payload)
            .map_err(|refusal| self.refuse(refusal, now_ms))
    }

    /// The report of the drops held since the last one, when the interval has
    /// passed at `now_ms`; `None` when there are none or it has not.
    pub fn flush(&mut self, now_ms: u64) -> Option<Report> {
        self.report_due(now_ms)
    }

    fn refuse(&mut self, refusal: Refusal, now_ms: u64) -> Dropped {
        let counter = match refusal {
            Refusal::Undecodable => &mut self.counts.undecodable,
            Refusal::Absent { .. } => &mut self.counts.absent,
            Refusal::NotListed { .. } => &mut self.counts.not_listed,
        };
        *counter = counter.saturating_add(1);
        self.pending = self.pending.saturating_add(1);
        self.latest = Some(refusal);
        Dropped {
            refusal,
            report: self.report_due(now_ms),
        }
    }

    fn report_due(&mut self, now_ms: u64) -> Option<Report> {
        let due = generated::drop_report_due(
            self.pending,
            self.last_report_ms.is_some(),
            self.last_report_ms.unwrap_or(0),
            now_ms,
            self.plan.report_interval_ms,
        );
        match (due, self.latest) {
            (REPORT_NOW, Some(latest)) => {
                let report = Report {
                    dropped: self.pending,
                    latest,
                };
                self.pending = 0;
                self.last_report_ms = Some(now_ms);
                Some(report)
            }
            (REPORT_REBASE, _) => {
                self.last_report_ms = Some(now_ms);
                None
            }
            _ => None,
        }
    }
}

// Whether the drops held are reported is an SCE `algorithm` document
// (`sources/algorithms/drop_report_due.scxml`), committed at `out/wz-app-frame/` and
// `include!`-ed from there (regenerated by `scripts/regen-codegen.sh`); the keyer keeps the count
// and the instant, and acts on its answer.
pub(crate) mod generated {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-app-frame",
        "/drop_report_due.rs"
    ));
}

/// What `drop_report_due` answers when the drops held stay held. The keyer acts on the other two
/// answers alone; the oracle that names this one is in the keyer's tests, which read their schemas
/// from `.proto` text.
#[cfg(all(test, feature = "proto-text"))]
pub(crate) const REPORT_HOLD: u8 = 0;
/// What it answers when the drops held are reported now.
pub(crate) const REPORT_NOW: u8 = 1;
/// What it answers when the clock reads earlier than the last report: hold them, and start the
/// interval again from now.
pub(crate) const REPORT_REBASE: u8 = 2;

/// The position of a value read from the wire in the list of a key field.
fn position(values: &[KeyValue], value: Item<'_>) -> Option<usize> {
    let number = match value {
        Item::Signed(v) => i128::from(v),
        Item::Unsigned(v) => i128::from(v),
        Item::Enum(number) => i128::from(number),
        Item::Text(text) => {
            return values
                .iter()
                .position(|v| matches!(v, KeyValue::Text(one) if one == text));
        }
        _ => return None,
    };
    values
        .iter()
        .position(|v| matches!(v, KeyValue::Integer(one) if *one == number))
}

/// Why the last values were not given their storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageRefusal {
    /// The storage has fewer bytes than the instances need.
    TooSmall {
        /// The bytes the instances need, `None` when the product overflows.
        needed: Option<usize>,
        /// The bytes given.
        given: usize,
    },
    /// The heap has no room for the length of each instance's value.
    NoRoom,
}

wz_session_core::nested_pieces!(StorageRefusal);

impl Pieces for StorageRefusal {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::TooSmall {
                needed: Some(needed),
                given,
            } => put_pieces!(
                out,
                "the storage is ",
                given,
                " bytes and the last values need ",
                needed
            ),
            Self::TooSmall { needed: None, .. } => {
                out.put("the last values need more bytes than an address can count")
            }
            Self::NoRoom => out.put("no memory is left for the lengths of the last values"),
        }
    }
}

impl fmt::Display for StorageRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// Why a value was not kept as an instance's last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordError {
    /// An instance the storage has no room for.
    NoSuchInstance {
        /// The instance given.
        instance: usize,
        /// How many the storage holds.
        instances: usize,
    },
    /// A value longer than an instance's room.
    TooLong {
        /// The value's length.
        len: usize,
        /// The room each instance has.
        capacity: usize,
    },
}

wz_session_core::nested_pieces!(RecordError);

impl Pieces for RecordError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::NoSuchInstance {
                instance,
                instances,
            } => put_pieces!(
                out,
                "instance ",
                instance,
                " is not one of the ",
                instances,
                " the storage holds"
            ),
            Self::TooLong { len, capacity } => put_pieces!(
                out,
                "a value of ",
                len,
                " bytes does not fit the ",
                capacity,
                " each instance has"
            ),
        }
    }
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// The bytes the last values of `instances` instances take, `capacity` for each; `None` when no
/// address counts them.
pub fn last_values_bytes(instances: usize, capacity: usize) -> Option<usize> {
    instances.checked_mul(capacity)
}

/// The last value of each instance, in storage the caller gives: `capacity`
/// bytes for each, the first instance's first.
#[derive(Debug)]
pub struct LastValues<S> {
    storage: S,
    capacity: usize,
    /// The length of each instance's value; `None` before its first.
    lens: Vec<Option<usize>>,
}

impl<S: AsRef<[u8]> + AsMut<[u8]>> LastValues<S> {
    /// Last values of `instances` instances, `capacity` bytes each, kept in
    /// `storage`.
    ///
    /// # Errors
    ///
    /// Storage of fewer than `instances * capacity` bytes, or a heap with no room for the
    /// lengths.
    pub fn new(storage: S, instances: usize, capacity: usize) -> Result<Self, StorageRefusal> {
        let given = storage.as_ref().len();
        let needed = last_values_bytes(instances, capacity);
        if !matches!(needed, Some(n) if n <= given) {
            return Err(StorageRefusal::TooSmall { needed, given });
        }
        let mut lens = heap_rows(instances).map_err(|_| StorageRefusal::NoRoom)?;
        lens.resize(instances, None);
        Ok(Self {
            storage,
            capacity,
            lens,
        })
    }

    /// How many instances it holds a value for.
    pub fn instances(&self) -> usize {
        self.lens.len()
    }

    /// The room each instance has.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Keep `value` as the last of `instance`.
    ///
    /// # Errors
    ///
    /// An instance it has no room for, or a value longer than the room; the
    /// value it held is kept.
    pub fn record(&mut self, instance: usize, value: &[u8]) -> Result<(), RecordError> {
        match admit(instance, self.lens.len(), value.len(), self.capacity) {
            Admission::NoSuchInstance => {
                return Err(RecordError::NoSuchInstance {
                    instance,
                    instances: self.lens.len(),
                })
            }
            Admission::TooLong => {
                return Err(RecordError::TooLong {
                    len: value.len(),
                    capacity: self.capacity,
                })
            }
            Admission::Record => {}
        }
        let start = instance * self.capacity;
        self.storage.as_mut()[start..start + value.len()].copy_from_slice(value);
        self.lens[instance] = Some(value.len());
        Ok(())
    }

    /// The last value of `instance`; `None` before its first, and for an
    /// instance it has no room for.
    pub fn last(&self, instance: usize) -> Option<&[u8]> {
        let len = (*self.lens.get(instance)?)?;
        let start = instance * self.capacity;
        Some(&self.storage.as_ref()[start..start + len])
    }
}

/// What became of the last value of the instance a frame was judged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastOutcome {
    /// The payload is now the instance's last value.
    Recorded,
    /// The frame is not intact, so it changed no state of its instance.
    NotIntact,
    /// The payload is longer than an instance's room; the value before it is
    /// kept.
    TooLong {
        /// The payload's length.
        len: usize,
        /// The room each instance has.
        capacity: usize,
    },
    /// No last values are kept.
    NotKept,
}

/// A frame judged in its instance's stream, or dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    /// The frame's payload is an instance, and its stream judged it.
    Instance {
        /// The instance, which is the stream.
        instance: usize,
        /// The stream's verdict.
        verdict: Verdict,
        /// What became of the instance's last value.
        last: LastOutcome,
    },
    /// The payload is no instance: the frame was not judged and moved nothing.
    Dropped(Dropped),
}

/// Why a frame was not judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JudgeError {
    /// The receiver chooses its streams by sender. An instance and a sender
    /// are two ways to name one stream, and a message has one of them.
    SenderKeyed,
    /// The receiver keeps fewer streams than the keyer has instances.
    TooFewStreams {
        /// The receiver's streams.
        streams: usize,
        /// The keyer's instances.
        instances: usize,
    },
    /// The last values hold fewer instances than the keyer has.
    TooFewLastValues {
        /// The instances the last values hold.
        kept: usize,
        /// The keyer's instances.
        instances: usize,
    },
    /// The receiver refused the frame.
    Receive(ReceiveError),
}

wz_session_core::nested_pieces!(JudgeError);

impl Pieces for JudgeError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::SenderKeyed => out.put(
                "the receiver keeps its streams per sender, and instance keys and sender slots \
                 are exclusive on one message",
            ),
            Self::TooFewStreams { streams, instances } => put_pieces!(
                out,
                "the receiver keeps ",
                streams,
                " streams and the keyer has ",
                instances,
                " instances"
            ),
            Self::TooFewLastValues { kept, instances } => put_pieces!(
                out,
                "the last values hold ",
                kept,
                " instances and the keyer has ",
                instances
            ),
            Self::Receive(e) => e.put_to(out),
        }
    }
}

impl fmt::Display for JudgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// Judge `frame`, received at `now_ms`, in the stream of the instance its
/// payload is, and keep the payload of an intact frame as that instance's last
/// value when `last` is given. A payload that is no instance is dropped and
/// counted by the keyer, and the receiver does not see it.
///
/// # Errors
///
/// A receiver keyed by sender, or one, or last values, with fewer instances
/// than the keyer; the receiver's refusal of the frame.
pub fn judge<S: AsRef<[u8]> + AsMut<[u8]>>(
    keyer: &mut Keyer,
    receiver: &mut Receiver,
    last: Option<&mut LastValues<S>>,
    frame: &[u8],
    now_ms: u64,
) -> Result<Judged, JudgeError> {
    if receiver.keyed_by_sender() {
        return Err(JudgeError::SenderKeyed);
    }
    if receiver.streams() < keyer.instances() {
        return Err(JudgeError::TooFewStreams {
            streams: receiver.streams(),
            instances: keyer.instances(),
        });
    }
    if let Some(kept) = last.as_ref().map(|l| l.instances()) {
        if kept < keyer.instances() {
            return Err(JudgeError::TooFewLastValues {
                kept,
                instances: keyer.instances(),
            });
        }
    }
    let Some(payload) = crate::e2e_frame::body(receiver.profile(), frame) else {
        return Ok(Judged::Dropped(keyer.refuse(Refusal::Undecodable, now_ms)));
    };
    let instance = match keyer.index(&payload, now_ms) {
        Ok(instance) => instance,
        Err(dropped) => return Ok(Judged::Dropped(dropped)),
    };
    let verdict = receiver
        .receive(instance, frame, now_ms)
        .map_err(JudgeError::Receive)?;
    let last = match last {
        None => LastOutcome::NotKept,
        Some(_) if verdict.status == Status::Integrity => LastOutcome::NotIntact,
        Some(store) => match store.record(instance, &payload) {
            Ok(()) => LastOutcome::Recorded,
            Err(RecordError::TooLong { len, capacity }) => LastOutcome::TooLong { len, capacity },
            Err(RecordError::NoSuchInstance { .. }) => LastOutcome::NotKept,
        },
    };
    Ok(Judged::Instance {
        instance,
        verdict,
        last,
    })
}

/// A payload protected on its instance's counter stream, or dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyedFrame {
    /// The payload is an instance, and its stream's sender built the frame.
    Built {
        /// The instance, which is the stream.
        instance: usize,
        /// The frame.
        frame: Protected,
    },
    /// The payload is no instance this node sends: no frame was built, and no
    /// counter value was consumed.
    Dropped(Dropped),
}

/// Why a payload was not protected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectError {
    /// The sender keeps fewer streams than the keyer has instances.
    TooFewStreams {
        /// The sender's streams.
        streams: usize,
        /// The keyer's instances.
        instances: usize,
    },
    /// The sender refused the frame.
    Send(SendError),
}

wz_session_core::nested_pieces!(ProtectError);

impl Pieces for ProtectError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::TooFewStreams { streams, instances } => put_pieces!(
                out,
                "the sender keeps ",
                streams,
                " streams and the keyer has ",
                instances,
                " instances"
            ),
            Self::Send(e) => e.put_to(out),
        }
    }
}

impl fmt::Display for ProtectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// Protect `payload`, about to be sent at `now_ms`, on the counter stream of
/// the instance it is: [`protect_into`] into a buffer made here.
///
/// # Errors
///
/// A sender with fewer streams than the keyer has instances; the sender's
/// refusal of the frame.
pub fn protect(
    keyer: &mut Keyer,
    sender: &mut StreamSender,
    payload: &[u8],
    now_ms: u64,
) -> Result<KeyedFrame, ProtectError> {
    let mut bytes = alloc::vec![0u8; sender.frame_bytes(payload.len())];
    Ok(
        match protect_into(keyer, sender, payload, now_ms, &mut bytes)? {
            KeyedWritten::Dropped(dropped) => KeyedFrame::Dropped(dropped),
            KeyedWritten::Built { instance, written } => {
                bytes.truncate(written.len);
                KeyedFrame::Built {
                    instance,
                    frame: Protected {
                        bytes,
                        counter: written.counter,
                        from_cache: written.from_cache,
                    },
                }
            }
        },
    )
}

/// A payload protected into the caller's buffer on its instance's counter stream, or dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyedWritten {
    /// The payload is an instance, and its stream's sender wrote the frame at the start of the
    /// buffer.
    Built {
        /// The instance, which is the stream.
        instance: usize,
        /// What was written.
        written: Written,
    },
    /// The payload is no instance this node sends: nothing was written, and no
    /// counter value was consumed.
    Dropped(Dropped),
}

/// Protect `payload`, about to be sent at `now_ms`, on the counter stream of the instance it is,
/// into `out` from its start ([`StreamSender::protect_into`]). Nothing is allocated, and a call
/// that does not build the frame writes nothing to `out`.
///
/// # Errors
///
/// A sender with fewer streams than the keyer has instances; the sender's
/// refusal of the frame, a buffer shorter than it among them.
pub fn protect_into(
    keyer: &mut Keyer,
    sender: &mut StreamSender,
    payload: &[u8],
    now_ms: u64,
    out: &mut [u8],
) -> Result<KeyedWritten, ProtectError> {
    if sender.streams() < keyer.instances() {
        return Err(ProtectError::TooFewStreams {
            streams: sender.streams(),
            instances: keyer.instances(),
        });
    }
    match keyer.index(payload, now_ms) {
        Err(dropped) => Ok(KeyedWritten::Dropped(dropped)),
        Ok(instance) => sender
            .protect_into(instance, payload, out)
            .map(|written| KeyedWritten::Built { instance, written })
            .map_err(ProtectError::Send),
    }
}
