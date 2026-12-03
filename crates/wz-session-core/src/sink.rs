// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sample-delivery seam (`SampleView` accessor contract + `SampleSink`
//! trait + the `alloc`-only `BoxedSink` closure adapter) for the
//! application-layer subscriber registries.
//!
//! Model B (statechart-event) callback architecture: a subscriber
//! registry dispatches matched samples through a Dependency-Inversion
//! seam rather than a hard-coded `Box<dyn FnMut>`, so one registry
//! implementation backs both profiles (ARCHITECTURE.md §2.4 static-first,
//! dynamic-opt-in):
//!
//! - **AP / `alloc` on** — `BoxedSink` wraps a heap closure; the
//!   registry stores a homogeneous `BoxedSink`, type-erasing arbitrary
//!   capturing closures via the heap (the §2.3-note dynamic-opt-in side).
//! - **MCU / `alloc` off** — the consumer (a hand-written app, or the
//!   SCE-Mesh / wz-standalone switchboard generator) supplies a closed
//!   `enum` whose variants route to codegen'd Worker producers /
//!   statechart `on_sample` ingress; each variant impls [`SampleSink`]
//!   with no heap. wz ships only the trait + the AP adapter; the no-heap
//!   sink is the consumer's (generated or hand-written) type.
//!
//! **Delivery currency = [`SampleView`], an accessor *contract*, not a
//! data type.** The owned `crate::sample::Sample` (AP retention form)
//! and the SCE link-runtime `Sample<'pool>` borrowed ingress (MCU/Mesh)
//! each `impl SampleView`, so the registry trait depends on one read
//! contract (DIP + ISP) rather than re-projecting into a third sample
//! struct. [`deliver`](SampleSink::deliver) takes `&dyn SampleView` — a
//! borrowed fat pointer, no heap and no copy — so the dispatch site
//! passes its native sample directly (`&owned as &dyn SampleView`) with
//! no projection step. wz-session-core defines only the trait; the
//! `impl SampleView for sce::Sample<'pool>` lives in the bridge crate
//! where both types are visible (a wz hand-written impl, NOT an
//! SCE-codegen one — the RFC#1 "no external trait impl" rule is about
//! generated code and is unaffected).
//!
//! SCE-generated code never impls [`SampleSink`] directly either: a wz
//! adapter wraps the SCE-owned ingress handle and impls the trait over
//! it. `BoxedSink` (the closure case) is such an adapter. Statechart
//! injection, by contrast, does NOT go through a `SampleSink`: it is a
//! distinct inbound adapter that threads the engine ingress port rather
//! than storing an engine handle — see [`crate::switchboard`] (R311gh
//! supersedes the gc-1 `StatechartSink`-as-`SampleSink` shape).

#[cfg(feature = "alloc")]
use alloc::boxed::Box;

use crate::reliability::Reliability;
use crate::sample_kind::SampleKind;

/// Read-only accessor contract for an inbound sample handed to a
/// [`SampleSink`]. This is the delivery currency (passed as
/// `&dyn SampleView`); see the [module docs](self) for why it is a
/// contract rather than a new data representation. Object-safe; the impls
/// return borrows tied to the source, so delivery stays heap-free and
/// copy-free.
///
/// The four routing-essential accessors (resolved keyexpr literal,
/// payload bytes, Put/Del kind, link-layer reliability) are
/// unconditional — every profile reads them. The richer metadata
/// accessors are provided methods that default to `None`. QoS, the attachment
/// and the source identification are there on every profile that selects a storage
/// profile (their types are plain values and a slice); the timestamp and the encoding
/// are read on every profile as their parts ([`timestamp_parts`](Self::timestamp_parts),
/// [`encoding_parts`](Self::encoding_parts): borrowed, so nothing is built to answer),
/// and as the owned hints (`timestamp`, `encoding`) on the `alloc` profile only,
/// whose `crate::sample::Sample` overrides all of them so an AP subscriber keeps
/// full-fidelity field access through the seam. The loose-bytes [`BorrowedSample`]
/// keeps the `None` defaults.
pub trait SampleView {
    /// Resolved keyexpr literal (peer DECLARE table lookup already applied).
    fn keyexpr(&self) -> &str;
    /// Payload bytes. Empty for a Del sample.
    fn payload(&self) -> &[u8];
    /// Put vs Del discriminant.
    fn kind(&self) -> SampleKind;
    /// Link-layer reliability classification of the carrying frame.
    fn reliability(&self) -> Reliability;

    /// The key of the session's key arena whose whole text [`Self::keyexpr`] is, when the view
    /// read the keyexpr out of a row that keeps it there (a peer's alias with no suffix): a
    /// holder that keeps the sample past the call may hold the key's block
    /// ([`KeyRef::hold_apart`](crate::key_arena::KeyRef::hold_apart)) and read the keyexpr there
    /// rather than copy it. Defaults to `None`.
    fn keyexpr_held(&self) -> Option<&crate::key_arena::KeyRef> {
        None
    }

    /// QoS level decoded from the Push outer extension chain, if any.
    /// Defaults to `None` for views carrying no QoS.
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> Option<crate::sample::QosLevel> {
        None
    }
    /// Body-level attachment blob, if present. Defaults to `None`.
    #[cfg(feature = "storage-profile")]
    fn attachment(&self) -> Option<&[u8]> {
        None
    }
    /// The attachment as the shareable value the view holds it in, when it holds
    /// one: the twin of [`payload_shared`](Self::payload_shared). The view of a
    /// received [`Sample`](crate::sample::Sample) answers with the range of the
    /// frame the attachment arrived in, so a subscriber that keeps the sample
    /// takes a second reference to that storage instead of copying the bytes out.
    /// Defaults to `None`, and a view that answers `None` here while
    /// [`attachment`](Self::attachment) answers `Some` is retained by copying.
    #[cfg(feature = "alloc")]
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        None
    }
    /// Body-level timestamp hint, if present. Defaults to `None`.
    #[cfg(feature = "alloc")]
    fn timestamp(&self) -> Option<&crate::sample::TimestampHint> {
        None
    }
    /// The timestamp stack the message carried (Push extension `0x7`), if it was instrumented.
    /// Defaults to `None`.
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        None
    }
    /// Whether the message came in over a link, and so was routed to this node, as against one
    /// this session published itself. Defaults to `false`.
    #[cfg(feature = "pubsub-ts-stack")]
    fn routed(&self) -> bool {
        false
    }
    /// The zid the handshake of the link the message came over gave for the node at the link's
    /// far end, when the view carries it: none for a message of this session's own, one a
    /// program made, and one whose engine states no link. Not the node a routed message names as
    /// its source ([`Self::source_info`]): the link's peer is the node that forwarded it.
    /// Defaults to `None`.
    #[cfg(feature = "link-peer")]
    fn link_peer(&self) -> Option<crate::session_zid::SessionZid> {
        None
    }
    /// Body-level encoding hint (Put-only on the wire), if present.
    /// Defaults to `None`.
    #[cfg(feature = "alloc")]
    fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
        None
    }
    /// Body-level source identification, if present. Defaults to `None`.
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        None
    }
    /// The body-level timestamp read where it lies, if present: the NTP64 time word
    /// and the zid prefix bytes, which is what `timestamp`'s hint
    /// holds, without the hint. Nothing is built to answer, so it is the accessor of a
    /// profile with no allocator. Defaults to `None`.
    fn timestamp_parts(&self) -> Option<(u64, &[u8])> {
        None
    }
    /// The body-level encoding read where it lies (Put-only on the wire), if present:
    /// the packed id and the schema's bytes, as `encoding`'s hint
    /// holds them. Defaults to `None`.
    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        None
    }
    /// The payload as the shareable value the view holds it in, when it holds
    /// one: the view of a received [`Sample`](crate::sample::Sample) answers with
    /// the range of the frame it arrived in, so a subscriber that keeps the sample
    /// past the call ([`Sample::from_view`](crate::sample::Sample::from_view))
    /// takes a second reference to that storage instead of copying the bytes out.
    /// Defaults to `None`: a view over loose borrowed bytes has nothing to share,
    /// and retaining it copies, as it always did.
    #[cfg(feature = "alloc")]
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        None
    }
    /// [`payload_shared`](Self::payload_shared) as a value the caller owns: for a caller that
    /// keeps it, the one reference it takes, where a borrowed answer is a reference the view
    /// holds and the caller takes another of. A view that builds the answer on demand builds
    /// it once, into the caller's hands, and holds none.
    #[cfg(feature = "alloc")]
    fn payload_shared_owned(&self) -> Option<crate::link::RxBytes> {
        self.payload_shared().cloned()
    }
    /// Whether this sample's keyexpr is the keyexpr of the sample the caller delivered to the
    /// same callback in the call just before this one, as the caller says. A callback that
    /// keeps a copy of the last key may then leave it as it is instead of writing it again. The
    /// default is `false`, which is always right: a view whose caller does not know says so.
    fn keyexpr_unchanged(&self) -> bool {
        false
    }
    /// Whether this sample is a plain Put: kind `Put`, and no attachment, timestamp, source
    /// info or encoding, so that every accessor of those answers as it does for a sample that
    /// has none. A callback that kept the fields of the sample before may then read only what
    /// a plain Put still varies in (its QoS and reliability). The default is `false`, which is
    /// always right.
    fn is_plain_put(&self) -> bool {
        false
    }
    /// For a plain Put ([`Self::is_plain_put`]), everything a callback that kept the sample
    /// before needs to take this one, in ONE call: where a callback that reads the view field
    /// by field asks the view six questions, each a call through the trait object. `None` for
    /// a view that is not a plain Put, or that cannot give the payload as a shared value, and
    /// the caller then reads the view as it always did.
    #[cfg(feature = "alloc")]
    fn plain_facts(&self) -> Option<PlainFacts> {
        None
    }
}

/// What [`SampleView::plain_facts`] hands over for a plain Put.
#[cfg(feature = "alloc")]
pub struct PlainFacts {
    /// The QoS level the record carried, if any.
    pub qos: Option<crate::sample::QosLevel>,
    /// The link-layer reliability of the carrying frame.
    pub reliability: Reliability,
    /// The key is the key of the sample delivered just before ([`SampleView::keyexpr_unchanged`]).
    pub key_unchanged: bool,
    /// The payload as a value the caller owns ([`SampleView::payload_shared_owned`]).
    pub payload: crate::link::RxBytes,
    /// The payload's length when the caller was told it is ONE run, which is what makes its
    /// slice boundaries a single number; `None` when that is not known.
    pub single_run_len: Option<usize>,
}

/// A [`SampleView`] over loose borrowed bytes — the canonical impl for a
/// keyexpr + payload not backed by an owned `crate::sample::Sample` or
/// a pool slot (a local-publish / loopback synthesised sample, and the
/// seam's own tests). One `SampleView` impl among several; not the
/// delivery currency itself (that is `&dyn SampleView`).
pub struct BorrowedSample<'a> {
    /// Resolved keyexpr literal.
    pub keyexpr: &'a str,
    /// Payload bytes. Empty for a Del sample.
    pub payload: &'a [u8],
    /// Put vs Del discriminant.
    pub kind: SampleKind,
    /// Link-layer reliability classification.
    pub reliability: Reliability,
}

impl SampleView for BorrowedSample<'_> {
    fn keyexpr(&self) -> &str {
        self.keyexpr
    }
    fn payload(&self) -> &[u8] {
        self.payload
    }
    fn kind(&self) -> SampleKind {
        self.kind
    }
    fn reliability(&self) -> Reliability {
        self.reliability
    }
}

/// The sample the session hands its subscribers, as one value: each part a borrow of where it
/// lies (the datagram a link lent, a rejoined message, the session's key arena, a frame of the
/// dispatch) or a value read off it. It is a [`SampleView`] like any other to a subscriber; a
/// reader that keeps its parts (the session's round of deliveries) reads them as fields, with no
/// call through a view.
///
/// The timestamp and the encoding are held as their parts. The owned hints
/// (`SampleView::timestamp`, `SampleView::encoding`) own heap, so a sample answers them only
/// when it was made to ([`Self::of`], and the sample of a Push read in place), each built from its
/// parts the first time it is asked for; one made by [`Self::new`] answers none, which is what a
/// sample of the delivery lane is.
#[cfg(feature = "storage-profile")]
pub struct SampleRef<'a> {
    /// Resolved keyexpr literal.
    pub keyexpr: &'a str,
    /// The key of the session's key arena `keyexpr` is the whole text of, when it is one
    /// ([`SampleView::keyexpr_held`]).
    pub held: Option<&'a crate::key_arena::KeyRef>,
    /// Payload bytes. Empty for a Del sample.
    pub payload: &'a [u8],
    /// The head of the receive buffer `payload` lies in, when it lies in one a holder that keeps
    /// the payload may take a share of rather than copy it; `None` for every other payload.
    pub payload_cell: Option<crate::byte_cells::PayloadCell>,
    /// Put vs Del discriminant.
    pub kind: SampleKind,
    /// Link-layer reliability classification of the carrying frame.
    pub reliability: Reliability,
    /// QoS level the message carried, if any.
    pub qos: Option<crate::sample::QosLevel>,
    /// Body-level attachment, if present.
    pub attachment: Option<&'a [u8]>,
    /// The packed encoding id and the schema's bytes, if an encoding is present.
    pub encoding: Option<(u32, Option<&'a [u8]>)>,
    /// The NTP64 time word and the clock id's bytes, if a timestamp is present.
    pub timestamp: Option<(u64, &'a [u8])>,
    /// Body-level source identification, if present.
    pub source_info: Option<&'a crate::sample::SourceInfo>,
    /// Whether the message came in over a link ([`SampleView::routed`]).
    #[cfg(feature = "pubsub-ts-stack")]
    pub routed: bool,
    /// The node at the far end of the link the message came over ([`SampleView::link_peer`]).
    #[cfg(feature = "link-peer")]
    pub link_peer: Option<crate::session_zid::SessionZid>,
    /// The hints built from the parts, for a sample that answers them.
    #[cfg(feature = "alloc")]
    pub(crate) hints: Option<Hints>,
    /// The storage `payload` lies in, when it lies in one a keeper may take a second reference to
    /// rather than copy the bytes out ([`SampleView::payload_shared`]).
    #[cfg(feature = "alloc")]
    pub payload_shared: Option<&'a crate::link::RxBytes>,
    /// The storage `attachment` lies in, as `payload_shared` ([`SampleView::attachment_shared`]).
    #[cfg(feature = "alloc")]
    pub attachment_shared: Option<&'a crate::link::RxBytes>,
    /// The timestamp stack the message carried, when it was instrumented
    /// ([`SampleView::ts_stack`]).
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
}

/// The owned hints a [`SampleRef`] that answers them builds from its parts, each once.
#[cfg(feature = "alloc")]
#[derive(Default)]
pub(crate) struct Hints {
    timestamp: core::cell::OnceCell<crate::sample::TimestampHint>,
    encoding: core::cell::OnceCell<crate::sample::EncodingHint>,
}

#[cfg(feature = "storage-profile")]
impl<'a> SampleRef<'a> {
    /// A sample of `kind` on `keyexpr` with `payload`, carrying nothing else and answering no
    /// hint.
    pub fn new(
        keyexpr: &'a str,
        payload: &'a [u8],
        kind: SampleKind,
        reliability: Reliability,
    ) -> Self {
        Self {
            keyexpr,
            held: None,
            payload,
            payload_cell: None,
            kind,
            reliability,
            qos: None,
            attachment: None,
            encoding: None,
            timestamp: None,
            source_info: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            #[cfg(feature = "link-peer")]
            link_peer: None,
            #[cfg(feature = "alloc")]
            hints: None,
            #[cfg(feature = "alloc")]
            payload_shared: None,
            #[cfg(feature = "alloc")]
            attachment_shared: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        }
    }

    /// What `view` hands, read once: its timestamp and encoding where it holds them or off its
    /// hints (`timestamp_carried`, `encoding_carried`), answering the hints as a view that
    /// holds them owned does.
    pub fn of(view: &'a dyn SampleView) -> Self {
        Self {
            keyexpr: view.keyexpr(),
            held: view.keyexpr_held(),
            payload: view.payload(),
            payload_cell: None,
            kind: view.kind(),
            reliability: view.reliability(),
            qos: view.qos(),
            attachment: view.attachment(),
            #[cfg(feature = "alloc")]
            encoding: encoding_carried(view),
            #[cfg(not(feature = "alloc"))]
            encoding: view.encoding_parts(),
            #[cfg(feature = "alloc")]
            timestamp: timestamp_carried(view),
            #[cfg(not(feature = "alloc"))]
            timestamp: view.timestamp_parts(),
            source_info: view.source_info(),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: view.routed(),
            #[cfg(feature = "link-peer")]
            link_peer: view.link_peer(),
            #[cfg(feature = "alloc")]
            hints: Some(Hints::default()),
            #[cfg(feature = "alloc")]
            payload_shared: view.payload_shared(),
            #[cfg(feature = "alloc")]
            attachment_shared: view.attachment_shared(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: view.ts_stack(),
        }
    }

    /// The same sample with its payload named in the receive buffer `cell` heads
    /// ([`Self::payload_cell`]).
    pub fn with_payload_cell(mut self, cell: Option<crate::byte_cells::PayloadCell>) -> Self {
        self.payload_cell = cell;
        self
    }

    /// The same sample carrying `peer` as the node at the far end of the link it came over
    /// ([`SampleView::link_peer`]): what an engine that knows the face a sample came over states.
    #[cfg(feature = "link-peer")]
    pub fn with_link_peer(mut self, peer: Option<crate::session_zid::SessionZid>) -> Self {
        self.link_peer = peer;
        self
    }

    /// The same sample with its timestamp hidden: none as parts or as a hint, and every other part
    /// as it is. What a subscriber that does not see timestamps is handed
    /// (`crate::timestamp_visibility`), made in place of a view over the sample.
    pub fn without_timestamp(&self) -> SampleRef<'a> {
        SampleRef {
            keyexpr: self.keyexpr,
            held: self.held,
            payload: self.payload,
            payload_cell: self.payload_cell,
            kind: self.kind,
            reliability: self.reliability,
            qos: self.qos,
            attachment: self.attachment,
            encoding: self.encoding,
            timestamp: None,
            source_info: self.source_info,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: self.routed,
            #[cfg(feature = "link-peer")]
            link_peer: self.link_peer,
            #[cfg(feature = "alloc")]
            hints: self.hints.as_ref().map(|_| Hints::default()),
            #[cfg(feature = "alloc")]
            payload_shared: self.payload_shared,
            #[cfg(feature = "alloc")]
            attachment_shared: self.attachment_shared,
            // The timestamp stack is not the timestamp: an entity that does not see timestamps
            // still sees the stack, as it did through a view that hid the timestamp alone.
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack,
        }
    }
}

#[cfg(feature = "storage-profile")]
impl SampleView for SampleRef<'_> {
    fn keyexpr(&self) -> &str {
        self.keyexpr
    }
    fn keyexpr_held(&self) -> Option<&crate::key_arena::KeyRef> {
        self.held
    }
    fn payload(&self) -> &[u8] {
        self.payload
    }
    fn kind(&self) -> SampleKind {
        self.kind
    }
    fn reliability(&self) -> Reliability {
        self.reliability
    }
    fn qos(&self) -> Option<crate::sample::QosLevel> {
        self.qos
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.attachment
    }
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        self.source_info
    }
    fn timestamp_parts(&self) -> Option<(u64, &[u8])> {
        self.timestamp
    }
    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        self.encoding
    }
    #[cfg(feature = "alloc")]
    fn timestamp(&self) -> Option<&crate::sample::TimestampHint> {
        let (time, zid) = self.timestamp?;
        let hints = self.hints.as_ref()?;
        crate::once_built::get_or_build(&hints.timestamp, || crate::sample::TimestampHint {
            time,
            zid: crate::sample::TimestampZid::new(zid).unwrap_or_default(),
        })
    }
    #[cfg(feature = "alloc")]
    fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
        let (packed_id, schema) = self.encoding?;
        let hints = self.hints.as_ref()?;
        // A schema the heap has no room to copy leaves no hint, and a later reader asks again; the
        // parts are read where they lie whatever the heap holds (`encoding_parts`).
        crate::once_built::try_get_or_build(&hints.encoding, || {
            let schema = match schema {
                Some(schema) => Some(crate::bounded::heap_copy(schema)?),
                None => None,
            };
            Some(crate::sample::EncodingHint { packed_id, schema })
        })
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn routed(&self) -> bool {
        self.routed
    }
    #[cfg(feature = "link-peer")]
    fn link_peer(&self) -> Option<crate::session_zid::SessionZid> {
        self.link_peer
    }
    #[cfg(feature = "alloc")]
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        self.payload_shared
    }
    #[cfg(feature = "alloc")]
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        self.attachment_shared
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        self.ts_stack
    }
}

/// Sample-delivery sink: the Dependency-Inversion seam a subscriber
/// registry dispatches matched samples through. See the [module
/// docs](self) for the AP (`BoxedSink`) vs MCU (consumer-supplied
/// closed `enum`) backing contract.
pub trait SampleSink {
    /// Deliver one matched sample. The [`SampleView`] is borrowed for the
    /// duration of the call only.
    fn deliver(&mut self, sample: &dyn SampleView);

    /// Deliver one matched plain `Put` of a received frame
    /// ([`PlainSample`]). The default is [`Self::deliver`]; a sink that can keep what
    /// it needs of the sample as a range of the frame (a reference to the frame's
    /// storage, not a copy of the payload) overrides it, and then also
    /// [`Self::end_plain_frame`].
    #[cfg(feature = "alloc")]
    fn deliver_plain(&mut self, sample: &PlainSample<'_>) {
        self.deliver(sample);
    }

    /// The frame whose plain `Put`s were just offered through [`Self::deliver_plain`]
    /// has no more records for this table: a sink that gathered them hands over what it
    /// has. Called on every sink of the table after each such frame, matched or not, so
    /// it must cost nothing when nothing was gathered.
    #[cfg(feature = "alloc")]
    fn end_plain_frame(&mut self) {}
}

/// How a table hands a matched subscriber row to the context it is delivered through: as a
/// shared reference where calls of the row may read it where it lies on another thread while the
/// table is held ([`RowCallback::READS_ROW_IN_PLACE`](crate::row_callback::RowCallback)), so the
/// dispatch never makes an exclusive reference to a row someone else reads, and exclusively where
/// only the holder of the table reaches the row.
pub enum RowAccess<'r, Row> {
    /// A row read where it lies by calls that may outlive the table's hold.
    InPlace(&'r Row),
    /// A row only the holder of the table reaches.
    Held(&'r mut Row),
}

impl<'r, Row> RowAccess<'r, Row> {
    /// The row, to read.
    pub fn row(&self) -> &Row {
        match self {
            Self::InPlace(row) => row,
            Self::Held(row) => row,
        }
    }

    /// The row to change, where the table holds it alone; `None` for a row read in place.
    pub fn held(self) -> Option<&'r mut Row> {
        match self {
            Self::InPlace(_) => None,
            Self::Held(row) => Some(row),
        }
    }
}

/// Where a row stands in the fan-out of one sample: the first row the sample is handed, or one after
/// it. Only the dispatch that hands a sample to its rows makes one, once for each sample
/// (`Self::begin`), and every delivery is handed one, so a context that gathers what it is handed
/// tells the rows of one sample from those of the next without comparing the samples, and no path
/// can hand a row a sample without saying which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FanOut {
    first: bool,
}

impl FanOut {
    /// The turn of the first row a sample is handed.
    pub(crate) const fn begin() -> Self {
        Self { first: true }
    }

    /// The turn of a row after the first, of the same sample.
    pub(crate) const fn later() -> Self {
        Self { first: false }
    }

    /// Whether this is the first row the sample is handed.
    pub const fn is_first(self) -> bool {
        self.first
    }
}

/// What a matched subscriber row is delivered through: the context the dispatch is handed with
/// the sample, so a row holds its own facts and no reference to the state it is delivered into.
/// Each call names the row by the id its table gives it (`Id`), so what the context records of a
/// delivery names the row the table's own way and the row keeps no copy of its id.
///
/// `()` is the context of a row that delivers itself (`Row: SampleSink`), which the table holds
/// alone: the heap profile's closures and a node's closed sinks. A row read in place is delivered
/// by a context of its own, through the shared row; `()` hands it nothing, and no row type that
/// is read in place is a [`SampleSink`].
pub trait SampleDelivery<Row, Id> {
    /// Deliver one matched sample to `row`, the row `id`, at `turn` of the sample's fan-out. The
    /// view is borrowed for the call.
    fn deliver(&mut self, id: Id, row: RowAccess<'_, Row>, sample: &dyn SampleView, turn: FanOut);

    /// Deliver one matched sample the dispatch holds as the session's own [`SampleRef`]; the
    /// default is [`Self::deliver`]. A context that keeps the sample's parts (the session's round
    /// of deliveries) overrides it to read them as fields rather than through the view.
    #[cfg(feature = "storage-profile")]
    fn deliver_ref(
        &mut self,
        id: Id,
        row: RowAccess<'_, Row>,
        sample: &SampleRef<'_>,
        turn: FanOut,
    ) {
        self.deliver(id, row, sample, turn);
    }

    /// Deliver one matched plain `Put` of a received frame ([`PlainSample`]); the default is
    /// [`Self::deliver`]. A context that overrides it to gather a frame's samples also overrides
    /// [`Self::end_plain_frame`].
    #[cfg(feature = "alloc")]
    fn deliver_plain(
        &mut self,
        id: Id,
        row: RowAccess<'_, Row>,
        sample: &PlainSample<'_>,
        turn: FanOut,
    ) {
        self.deliver(id, row, sample, turn);
    }

    /// The frame whose plain `Put`s were just offered has no more records for the table of
    /// `row`: called for every row after each such frame, matched or not, so it must cost nothing
    /// when nothing was gathered.
    #[cfg(feature = "alloc")]
    fn end_plain_frame(&mut self, id: Id, row: RowAccess<'_, Row>) {
        let _ = (id, row);
    }
}

impl<Row: SampleSink, Id> SampleDelivery<Row, Id> for () {
    fn deliver(
        &mut self,
        _id: Id,
        row: RowAccess<'_, Row>,
        sample: &dyn SampleView,
        _turn: FanOut,
    ) {
        if let Some(row) = row.held() {
            row.deliver(sample);
        }
    }

    #[cfg(feature = "alloc")]
    fn deliver_plain(
        &mut self,
        _id: Id,
        row: RowAccess<'_, Row>,
        sample: &PlainSample<'_>,
        _turn: FanOut,
    ) {
        if let Some(row) = row.held() {
            row.deliver_plain(sample);
        }
    }

    #[cfg(feature = "alloc")]
    fn end_plain_frame(&mut self, _id: Id, row: RowAccess<'_, Row>) {
        if let Some(row) = row.held() {
            row.end_plain_frame();
        }
    }
}

/// A plain `Put` of a received frame, as a [`SampleView`] over the frame it arrived in:
/// the keyexpr resolved for it, and the payload a range of the frame. A subscriber
/// that keeps the sample takes a second reference to the frame's storage
/// ([`SampleView::payload_shared`]) instead of copying the payload out; a sink that
/// gathers a frame's samples reads [`Self::frame`] and [`Self::payload_range`] and
/// keeps those.
#[cfg(feature = "alloc")]
pub struct PlainSample<'s> {
    keyexpr: &'s str,
    frame: &'s crate::link::RxBytes,
    range: (u32, u32),
    reliability: Reliability,
    qos: Option<crate::sample::QosLevel>,
    shared: core::cell::OnceCell<Option<crate::link::RxBytes>>,
    repeats_previous: bool,
    key_unchanged: bool,
    single_run: bool,
}

#[cfg(feature = "alloc")]
impl<'s> PlainSample<'s> {
    /// The sample of the `range` of `frame`, on `keyexpr`.
    pub fn new(
        keyexpr: &'s str,
        frame: &'s crate::link::RxBytes,
        range: (u32, u32),
        reliability: Reliability,
        qos: Option<crate::sample::QosLevel>,
    ) -> Self {
        Self {
            keyexpr,
            frame,
            range,
            reliability,
            qos,
            shared: core::cell::OnceCell::new(),
            repeats_previous: false,
            key_unchanged: false,
            single_run: false,
        }
    }

    /// Say that the frame this sample is a range of is ONE run of bytes
    /// ([`crate::link::RxBytes::single_run_len`] is `Some` for it), so that the payload, a
    /// range of it, is one run too and its slice boundaries are its length. A sink that
    /// delivers a whole frame's samples works it out once for the frame.
    #[must_use]
    pub fn with_single_run_frame(mut self) -> Self {
        self.single_run = true;
        self
    }

    /// Say that this sample's key is the key of the sample the caller handed to the same
    /// callback in the call just before this one ([`SampleView::keyexpr_unchanged`]). A caller
    /// sets it only when that is so.
    #[must_use]
    pub fn with_unchanged_key(mut self) -> Self {
        self.key_unchanged = true;
        self
    }

    /// Say that this sample's key is the key of the sample offered just before it in the same
    /// frame, to every sink of the table alike. A caller sets it only when that is so, and a
    /// sink that keeps a list of keys may then reuse the entry it used for the sample before
    /// instead of looking the key up again.
    #[must_use]
    pub fn repeating_the_previous_key(mut self) -> Self {
        self.repeats_previous = true;
        self
    }

    /// Whether this sample's key is the previous sample's, as the caller said
    /// ([`Self::repeating_the_previous_key`]).
    pub fn repeats_previous_key(&self) -> bool {
        self.repeats_previous
    }

    /// The frame the sample arrived in, whose storage a sink may take a reference to.
    pub fn frame(&self) -> &'s crate::link::RxBytes {
        self.frame
    }

    /// Where the payload lies in [`Self::frame`], as `start..end`.
    pub fn payload_range(&self) -> core::ops::Range<usize> {
        self.range.0 as usize..self.range.1 as usize
    }
}

#[cfg(feature = "alloc")]
impl SampleView for PlainSample<'_> {
    fn keyexpr(&self) -> &str {
        self.keyexpr
    }
    fn payload(&self) -> &[u8] {
        self.frame
            .as_slice()
            .get(self.payload_range())
            .unwrap_or_default()
    }
    fn kind(&self) -> SampleKind {
        SampleKind::Put
    }
    fn reliability(&self) -> Reliability {
        self.reliability
    }
    fn qos(&self) -> Option<crate::sample::QosLevel> {
        self.qos
    }
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        crate::once_built::get_or_build(&self.shared, || self.frame.subslice(self.payload_range()))
            .and_then(Option::as_ref)
    }
    fn payload_shared_owned(&self) -> Option<crate::link::RxBytes> {
        // Read through the borrowed answer when it was already built; otherwise built here,
        // for the caller alone, and kept nowhere.
        match self.shared.get() {
            Some(built) => built.clone(),
            None => self.frame.subslice(self.payload_range()),
        }
    }
    fn keyexpr_unchanged(&self) -> bool {
        self.key_unchanged
    }
    fn is_plain_put(&self) -> bool {
        // A plain `Put` of a frame has nothing else: its accessors are the defaults.
        true
    }
    // A frame's Put is read off a link, so it was routed to this node.
    #[cfg(feature = "pubsub-ts-stack")]
    fn routed(&self) -> bool {
        true
    }
    fn plain_facts(&self) -> Option<PlainFacts> {
        Some(PlainFacts {
            qos: self.qos,
            reliability: self.reliability,
            key_unchanged: self.key_unchanged,
            payload: self.payload_shared_owned()?,
            single_run_len: self
                .single_run
                .then(|| self.range.1.saturating_sub(self.range.0) as usize),
        })
    }
}

/// The closed sink of a node with no allocator: a function and the state it works on,
/// stored inline. Where `BoxedSink` erases the type of a capturing closure behind a
/// `Box`, this names it: the state is a field, the function is a plain `fn` that is
/// handed the state and the sample, so the registration stores nothing on the heap and
/// the registry that holds it is typed by `S`.
///
/// A node that makes one kind of registration (the admin node's one config-write
/// subscriber) types its table by this; one that makes several kinds writes the
/// closed `enum` this module's docs describe and implements [`SampleSink`] for it.
pub struct FnSink<S> {
    state: S,
    call: fn(&mut S, &dyn SampleView),
}

impl<S> FnSink<S> {
    /// A sink that calls `call` with `state` and each matched sample.
    pub const fn new(state: S, call: fn(&mut S, &dyn SampleView)) -> Self {
        Self { state, call }
    }
}

impl<S> SampleSink for FnSink<S> {
    fn deliver(&mut self, sample: &dyn SampleView) {
        (self.call)(&mut self.state, sample);
    }
}

/// AP / `alloc`-profile adapter: wraps an arbitrary capturing closure in
/// a heap `Box`, type-erasing it so a registry stores a homogeneous
/// `BoxedSink` list of differently-captured closures (the dynamic-opt-in
/// side, ARCHITECTURE.md §2.3 note / §2.4). No MCU counterpart — the
/// no-heap profile uses a consumer-supplied closed `enum` instead.
/// Heap closure type backing [`BoxedSink`]. Factored to a `type` per
/// `clippy::type_complexity` — the nested `&dyn SampleView` trait object
/// pushes the inline `Box<dyn FnMut(...)>` over the complexity threshold.
#[cfg(feature = "alloc")]
type BoxedSampleFn = Box<dyn FnMut(&dyn SampleView) + Send + 'static>;

/// What a [`BoxedSink`] holds: the heap form of a [`SampleSink`], `Send` so the registry
/// that stores it can cross threads. A capturing closure is one (see
/// [`BoxedSink::new`]); a sink that gathers the plain `Put`s of a frame implements the
/// two plain methods itself ([`BoxedSink::from_frame_sink`]).
#[cfg(feature = "alloc")]
pub trait FrameSink: Send + 'static {
    /// [`SampleSink::deliver`].
    fn sample(&mut self, view: &dyn SampleView);
    /// [`SampleSink::deliver_plain`]; the default delivers the sample as any other.
    fn plain(&mut self, sample: &PlainSample<'_>) {
        self.sample(sample);
    }
    /// [`SampleSink::end_plain_frame`].
    fn plain_frame_end(&mut self) {}
}

/// A capturing closure as a [`FrameSink`]: every sample is a call of it.
#[cfg(feature = "alloc")]
struct ClosureSink(BoxedSampleFn);

#[cfg(feature = "alloc")]
impl FrameSink for ClosureSink {
    fn sample(&mut self, view: &dyn SampleView) {
        (self.0)(view)
    }
}

#[cfg(feature = "alloc")]
pub struct BoxedSink {
    inner: Box<dyn FrameSink>,
}

#[cfg(feature = "alloc")]
impl BoxedSink {
    /// The heap bytes [`Self::new`] takes beside the closure's own: the box that holds the box
    /// of the closure. A closure that captures nothing takes no byte of its own.
    pub const WRAPPER_BYTES: usize = core::mem::size_of::<ClosureSink>();

    /// Wrap a capturing closure as a heap-stored sink.
    pub fn new(callback: impl FnMut(&dyn SampleView) + Send + 'static) -> Self {
        Self {
            inner: Box::new(ClosureSink(Box::new(callback))),
        }
    }

    /// Store a sink that answers the plain-`Put` methods itself.
    pub fn from_frame_sink(sink: impl FrameSink) -> Self {
        Self {
            inner: Box::new(sink),
        }
    }
}

#[cfg(feature = "alloc")]
impl SampleSink for BoxedSink {
    fn deliver(&mut self, sample: &dyn SampleView) {
        self.inner.sample(sample)
    }

    fn deliver_plain(&mut self, sample: &PlainSample<'_>) {
        self.inner.plain(sample)
    }

    fn end_plain_frame(&mut self) {
        self.inner.plain_frame_end()
    }
}

/// The timestamp `view` carries, read where it lies ([`SampleView::timestamp_parts`]) or, for a
/// view that holds it only as a hint, off the hint: how [`SampleRef::of`] reads it, so a reader of
/// the record reads either form.
#[cfg(feature = "alloc")]
fn timestamp_carried(view: &dyn SampleView) -> Option<(u64, &[u8])> {
    view.timestamp_parts().or_else(|| {
        view.timestamp()
            .map(|hint| (hint.time, hint.zid.as_slice()))
    })
}

/// The encoding `view` carries, read where it lies ([`SampleView::encoding_parts`]) or, for a
/// view that holds it only as a hint, off the hint, as [`timestamp_carried`] reads the timestamp.
#[cfg(feature = "alloc")]
fn encoding_carried(view: &dyn SampleView) -> Option<(u32, Option<&[u8]>)> {
    view.encoding_parts().or_else(|| {
        view.encoding()
            .map(|hint| (hint.packed_id, hint.schema.as_deref()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view that holds its timestamp and its encoding as hints, as parts where they lie, as both
    /// or as neither. Its parts differ from its hints, which no real view's do, so a test sees
    /// which form was read.
    #[cfg(feature = "alloc")]
    struct Carried {
        hint: bool,
        parts: bool,
        timestamp: crate::sample::TimestampHint,
        encoding: crate::sample::EncodingHint,
    }

    #[cfg(feature = "alloc")]
    impl SampleView for Carried {
        fn keyexpr(&self) -> &str {
            "k"
        }
        fn payload(&self) -> &[u8] {
            b""
        }
        fn kind(&self) -> SampleKind {
            SampleKind::Put
        }
        fn reliability(&self) -> Reliability {
            Reliability::Reliable
        }
        fn timestamp(&self) -> Option<&crate::sample::TimestampHint> {
            self.hint.then_some(&self.timestamp)
        }
        fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
            self.hint.then_some(&self.encoding)
        }
        fn timestamp_parts(&self) -> Option<(u64, &[u8])> {
            self.parts.then_some((7, &[0x22][..]))
        }
        fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
            self.parts.then_some((3, Some(&b"p"[..])))
        }
    }

    /// A view's timestamp and encoding are read where they lie when it holds them there, and off
    /// its hints when it holds them only so; a view with neither carries none. Turned red by a
    /// reading that drops either form or prefers the hint.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_views_timestamp_and_encoding_are_read_where_they_lie_or_off_its_hints() {
        let view = |hint, parts| Carried {
            hint,
            parts,
            timestamp: crate::sample::TimestampHint::new(5, &[0x11]).expect("a short id"),
            encoding: crate::sample::EncodingHint {
                packed_id: 1,
                schema: Some(b"h".to_vec()),
            },
        };
        let hinted = view(true, false);
        assert_eq!(timestamp_carried(&hinted), Some((5, &[0x11][..])));
        assert_eq!(encoding_carried(&hinted), Some((1, Some(&b"h"[..]))));
        let laid = view(false, true);
        assert_eq!(timestamp_carried(&laid), Some((7, &[0x22][..])));
        assert_eq!(encoding_carried(&laid), Some((3, Some(&b"p"[..]))));
        let both = view(true, true);
        assert_eq!(timestamp_carried(&both), Some((7, &[0x22][..])));
        assert_eq!(encoding_carried(&both), Some((3, Some(&b"p"[..]))));
        let neither = view(false, false);
        assert_eq!(timestamp_carried(&neither), None);
        assert_eq!(encoding_carried(&neither), None);
    }

    /// A view with every part, its timestamp held only as a hint.
    #[cfg(feature = "alloc")]
    struct Every {
        source: crate::sample::SourceInfo,
        timestamp: crate::sample::TimestampHint,
    }

    #[cfg(feature = "alloc")]
    impl SampleView for Every {
        fn keyexpr(&self) -> &str {
            "demo/every"
        }
        fn payload(&self) -> &[u8] {
            b"pay"
        }
        fn kind(&self) -> SampleKind {
            SampleKind::Put
        }
        fn reliability(&self) -> Reliability {
            Reliability::Reliable
        }
        fn qos(&self) -> Option<crate::sample::QosLevel> {
            Some(crate::sample::QosLevel::from_raw(0x1a))
        }
        fn attachment(&self) -> Option<&[u8]> {
            Some(&b"att"[..])
        }
        fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
            Some(&self.source)
        }
        fn timestamp(&self) -> Option<&crate::sample::TimestampHint> {
            Some(&self.timestamp)
        }
        fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
            Some((3, Some(&b"sch"[..])))
        }
    }

    /// The session's sample of a view holds every part the view hands, its timestamp read off the
    /// hint where the view holds it only so, and answers the same through its own view. Turned red
    /// by a part `SampleRef::of` drops, or by a timestamp read only where it lies.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_sample_of_a_view_holds_every_part_it_hands() {
        let view = Every {
            source: crate::sample::SourceInfo::new(&[0x51, 0x52], 9, 41),
            timestamp: crate::sample::TimestampHint::new(7, &[0x22, 0x23]).expect("a short id"),
        };
        let sample = SampleRef::of(&view);
        assert_eq!(
            (sample.keyexpr, sample.payload),
            ("demo/every", &b"pay"[..])
        );
        assert_eq!(
            (sample.kind, sample.reliability),
            (SampleKind::Put, Reliability::Reliable)
        );
        assert_eq!(sample.qos, Some(crate::sample::QosLevel::from_raw(0x1a)));
        assert_eq!(sample.attachment, Some(&b"att"[..]));
        assert_eq!(sample.encoding, Some((3, Some(&b"sch"[..]))));
        assert_eq!(sample.timestamp, Some((7, &[0x22u8, 0x23][..])));
        assert_eq!(sample.source_info, Some(&view.source));
        assert!(sample.held.is_none());
        let seen: &dyn SampleView = &sample;
        assert_eq!(seen.keyexpr(), "demo/every");
        assert_eq!(seen.timestamp_parts(), Some((7, &[0x22u8, 0x23][..])));
        assert_eq!(seen.encoding_parts(), Some((3, Some(&b"sch"[..]))));
        assert_eq!(seen.attachment(), Some(&b"att"[..]));
        assert_eq!(seen.source_info(), Some(&view.source));
        assert_eq!(seen.timestamp(), Some(&view.timestamp));
    }

    /// A sample made to answer the owned hints builds each from its parts the first time it is
    /// asked for; one made bare answers none while it holds the parts. Turned red by a hint built
    /// before it is asked for, or by a bare sample that answers one.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_hints_are_built_only_when_asked_and_only_by_a_sample_that_answers_them() {
        let zid = [0x07u8];
        let mut bare = SampleRef::new("k", b"", SampleKind::Put, Reliability::Reliable);
        bare.timestamp = Some((1, &zid[..]));
        bare.encoding = Some((5, Some(&b"s"[..])));
        assert!(bare.timestamp().is_none() && bare.encoding().is_none());
        assert_eq!(bare.timestamp_parts(), Some((1, &zid[..])));
        assert_eq!(bare.encoding_parts(), Some((5, Some(&b"s"[..]))));

        let hinted = SampleRef {
            hints: Some(Hints::default()),
            ..bare
        };
        let cells = hinted.hints.as_ref().expect("made to answer");
        assert!(
            cells.timestamp.get().is_none() && cells.encoding.get().is_none(),
            "not built before asked"
        );
        assert_eq!(
            hinted.timestamp(),
            crate::sample::TimestampHint::new(1, &zid).as_ref()
        );
        assert_eq!(
            hinted.encoding(),
            Some(&crate::sample::EncodingHint {
                packed_id: 5,
                schema: Some(b"s".to_vec()),
            })
        );
        assert!(
            cells.timestamp.get().is_some() && cells.encoding.get().is_some(),
            "built once asked"
        );
    }

    /// A context that keeps no parts of a sample is handed the session's sample through its view,
    /// at the turn it was given. Turned red by a default `deliver_ref` that hands nothing on.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn the_sessions_sample_reaches_a_context_that_reads_views() {
        struct Keys(std::vec::Vec<(std::string::String, bool)>);
        impl SampleDelivery<u8, u32> for Keys {
            fn deliver(
                &mut self,
                _id: u32,
                _row: RowAccess<'_, u8>,
                sample: &dyn SampleView,
                turn: FanOut,
            ) {
                self.0
                    .push((std::string::String::from(sample.keyexpr()), turn.is_first()));
            }
        }
        let mut keys = Keys(std::vec::Vec::new());
        let mut row = 0u8;
        let sample = SampleRef::new("demo/ref", b"p", SampleKind::Put, Reliability::Reliable);
        keys.deliver_ref(7, RowAccess::Held(&mut row), &sample, FanOut::begin());
        keys.deliver_ref(7, RowAccess::Held(&mut row), &sample, FanOut::later());
        assert_eq!(
            keys.0,
            [
                (std::string::String::from("demo/ref"), true),
                (std::string::String::from("demo/ref"), false)
            ]
        );
    }

    /// The sample with its timestamp hidden answers no timestamp, as parts or as a hint, and every
    /// other part as the sample does, its encoding hint included. Turned red by a hidden sample that
    /// keeps the timestamp or drops another part with it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_sample_without_its_timestamp_keeps_every_other_part() {
        let view = Every {
            source: crate::sample::SourceInfo::new(&[0x51, 0x52], 9, 41),
            timestamp: crate::sample::TimestampHint::new(7, &[0x22, 0x23]).expect("a short id"),
        };
        let sample = SampleRef::of(&view);
        let hidden = sample.without_timestamp();
        assert!(hidden.timestamp_parts().is_none() && hidden.timestamp().is_none());
        assert!(sample.timestamp_parts().is_some() && sample.timestamp().is_some());
        assert_eq!(
            (hidden.keyexpr(), hidden.payload()),
            (sample.keyexpr(), sample.payload())
        );
        assert_eq!(
            (hidden.kind(), hidden.reliability(), hidden.qos()),
            (sample.kind(), sample.reliability(), sample.qos())
        );
        assert_eq!(hidden.attachment(), sample.attachment());
        assert_eq!(hidden.encoding_parts(), sample.encoding_parts());
        assert_eq!(hidden.encoding(), sample.encoding());
        assert!(hidden.encoding().is_some());
        assert_eq!(hidden.source_info(), sample.source_info());
    }

    /// The session's sample of an owned sample, its timestamp hidden or not, answers the shared
    /// values the owned sample holds its payload and attachment in: the same values at the same
    /// address, so a holder takes a second reference to that storage and copies nothing. A sample
    /// of parts holds none. Turned red by a `SampleRef` that answers no shared value for a view
    /// that has one, or answers one of its own.
    ///
    /// The owned sample holds lent storage, as a received one does: an owned `Vec` has no
    /// storage a second reference can share, and its clone is a copy.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_sample_of_an_owned_sample_shares_its_payload_and_attachment() {
        let owned = crate::sample::Sample::new_put_shared(
            "demo/shared",
            crate::link::RxBytes::lend(std::vec![1u8, 2, 3]),
        )
        .with_attachment_shared(crate::link::RxBytes::lend(std::vec![4u8, 5]));
        let held_attachment = owned.attachment.as_ref().expect("an attachment");
        let sample = SampleRef::of(&owned);
        // The record names the storage as fields, read without a call through a view.
        assert!(core::ptr::eq(
            sample.payload_shared.expect("the payload's storage"),
            &owned.payload
        ));
        assert!(core::ptr::eq(
            sample.attachment_shared.expect("the attachment's storage"),
            held_attachment
        ));
        let hidden = sample.without_timestamp();
        for view in [&sample as &dyn SampleView, &hidden] {
            let payload = view.payload_shared().expect("the owned sample's payload");
            assert!(core::ptr::eq(payload, &owned.payload), "the same value");
            assert_eq!(
                payload.as_slice().as_ptr(),
                owned.payload.as_slice().as_ptr(),
                "the same storage"
            );
            let kept = view.payload_shared_owned().expect("a second reference");
            assert_eq!(kept.as_slice(), owned.payload.as_slice());
            // Without `rx-shared-bytes` a lent payload is owned, and a reference to it a copy.
            #[cfg(feature = "rx-shared-bytes")]
            assert_eq!(kept.as_slice().as_ptr(), owned.payload.as_slice().as_ptr());
            let attachment = view
                .attachment_shared()
                .expect("the owned sample's attachment");
            assert!(core::ptr::eq(attachment, held_attachment));
        }
        let parts = SampleRef::new("k", b"p", SampleKind::Put, Reliability::Reliable);
        assert!(parts.payload_shared().is_none() && parts.attachment_shared().is_none());
        assert!(parts.payload_shared_owned().is_none());
    }

    // A no-heap-style concrete sink: the shape an MCU consumer `enum`
    // variant takes. Impls `SampleSink` without `Box`, so it compiles +
    // runs on both the `alloc` and no-`alloc` profiles.
    #[derive(Default)]
    struct CountingSink {
        calls: u32,
        last_len: usize,
        last_key_len: usize,
        last_kind: SampleKind,
    }

    impl SampleSink for CountingSink {
        fn deliver(&mut self, sample: &dyn SampleView) {
            self.calls += 1;
            self.last_len = sample.payload().len();
            self.last_key_len = sample.keyexpr().len();
            self.last_kind = sample.kind();
        }
    }

    #[test]
    fn concrete_sink_reads_through_view_contract() {
        let mut sink = CountingSink::default();
        sink.deliver(&BorrowedSample {
            keyexpr: "home/temp",
            payload: b"21.5",
            kind: SampleKind::Put,
            reliability: Reliability::Reliable,
        });
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.last_len, 4);
        assert_eq!(sink.last_key_len, 9);
        assert_eq!(sink.last_kind, SampleKind::Put);
    }

    /// The owned answer is the payload's own range of the frame whether or not the borrowed one
    /// was built before it, and a view with nothing shared has none either way.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_plain_sample_hands_out_its_payload_range_as_an_owned_value() {
        let frame = crate::link::RxBytes::from(b"..HELLO..".to_vec());
        let sample = PlainSample::new("k", &frame, (2, 7), Reliability::Reliable, None);

        let before = sample.payload_shared_owned().expect("a range of the frame");
        assert_eq!(before.as_slice(), b"HELLO");
        assert_eq!(sample.payload(), b"HELLO");

        let borrowed = sample.payload_shared().expect("built on demand");
        assert_eq!(borrowed.as_slice(), b"HELLO");
        let after = sample
            .payload_shared_owned()
            .expect("the built one, shared");
        assert_eq!(after.as_slice(), b"HELLO");

        let loose = BorrowedSample {
            keyexpr: "k",
            payload: b"x",
            kind: SampleKind::Put,
            reliability: Reliability::Reliable,
        };
        assert!(loose.payload_shared_owned().is_none());
    }

    /// The one question a plain sample answers for a kept marshal gives what the field-by-field
    /// questions give, and the payload's length as a single run only when the sample was told
    /// its frame is one; a view that is not a plain Put answers none.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_plain_sample_answers_its_facts_in_one_call() {
        let frame = crate::link::RxBytes::from(b"..HELLO..".to_vec());
        let qos = Some(crate::sample::QosLevel::from_raw(0x1a));
        let plain = || PlainSample::new("k", &frame, (2, 7), Reliability::Reliable, qos);

        let told = plain().with_unchanged_key().with_single_run_frame();
        let facts = told.plain_facts().expect("a plain sample has facts");
        assert_eq!(facts.qos, told.qos());
        assert_eq!(facts.reliability, told.reliability());
        assert!(facts.key_unchanged);
        assert_eq!(facts.payload.as_slice(), b"HELLO");
        assert_eq!(facts.single_run_len, Some(5));

        let untold = plain();
        let facts = untold.plain_facts().expect("a plain sample has facts");
        assert!(!facts.key_unchanged);
        assert_eq!(facts.single_run_len, None, "not said to be one run");
        assert_eq!(facts.payload.as_slice(), b"HELLO");

        let loose = BorrowedSample {
            keyexpr: "k",
            payload: b"x",
            kind: SampleKind::Put,
            reliability: Reliability::Reliable,
        };
        assert!(loose.plain_facts().is_none());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn boxed_sink_dispatches_to_captured_closure() {
        use std::string::{String, ToString};
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let mut sink = BoxedSink::new(move |sample: &dyn SampleView| {
            seen_cb.lock().unwrap().push(sample.keyexpr().to_string());
        });

        sink.deliver(&BorrowedSample {
            keyexpr: "a/b",
            payload: b"",
            kind: SampleKind::Del,
            reliability: Reliability::Reliable,
        });
        sink.deliver(&BorrowedSample {
            keyexpr: "c/d",
            payload: b"x",
            kind: SampleKind::Put,
            reliability: Reliability::BestEffort,
        });

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], "a/b");
        assert_eq!(got[1], "c/d");
    }
}

#[cfg(all(test, feature = "link-peer", feature = "alloc"))]
mod link_peer_tests {
    use super::*;
    use crate::reliability::Reliability;
    use crate::sample_kind::SampleKind;
    use crate::session_zid::SessionZid;

    fn node(last: u8) -> SessionZid {
        SessionZid::new(&[0xc7, last]).expect("a zid")
    }

    /// A sample carries the link's peer its engine states, keeps it when its timestamp is hidden
    /// and when it is read again off its view, and carries none until one is stated.
    #[test]
    fn a_sample_carries_the_link_peer_its_engine_states() {
        let bare = SampleRef::new("a/b", b"p", SampleKind::Put, Reliability::Reliable);
        assert_eq!(bare.link_peer(), None, "none until the engine states one");
        let linked = bare.with_link_peer(Some(node(6)));
        assert_eq!(linked.link_peer(), Some(node(6)));
        assert_eq!(linked.without_timestamp().link_peer(), Some(node(6)));
        assert_eq!(SampleRef::of(&linked).link_peer(), Some(node(6)));
        let hidden = crate::timestamp_visibility::HiddenTimestamp(&linked);
        assert_eq!(hidden.link_peer(), Some(node(6)));
        assert_eq!(linked.with_link_peer(None).link_peer(), None);
    }
}
