// SCE-MAP: query_ext_entry:26 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use sce_forge_runtime::codec::{CodecError, SceCursor, SceReader, SceSink};
// RFC §synth-5-B: `VecSink` and the heap-backed `encode_to_vec` facade
// are gated on the `alloc` feature (see
// `backends/rust/forge-runtime/src/codec.rs`). MCU / `no_std` consumers see
// only the sink-based primary `encode` + `SliceSink` paths.
#[cfg(feature = "alloc")]
extern crate alloc;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;
#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::VecSink;

use super::ext_unit::ExtUnit;
use super::ext_zint::ExtZint;

use super::ext_unit::ExtUnitView;
use super::ext_zint::ExtZintView;
use super::query_value_zbuf::QueryValueZbufView;

/// A tag `QueryExtEntry` names no arm for, which its default arm holds: a
/// value inside the 2 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryExtEntryUnknownTag(u8);

#[allow(dead_code)]
impl QueryExtEntryUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits or
    /// is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            0..=2 => None,
            _ if tag > 3 => None,
            _ => Some(Self(tag)),
        }
    }

    /// The tag.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl ::sce_forge_runtime::codec::UnknownTag for QueryExtEntryUnknownTag {
    const SPACE: ::sce_forge_runtime::codec::TagSpace =
        ::sce_forge_runtime::codec::TagSpace::new(3, &[(0, 2)]);

    fn widened(self) -> u64 {
        u64::from(self.0)
    }

    fn from_admitted(tag: u64, _proof: ::sce_forge_runtime::codec::Admitted) -> Self {
        Self(tag as u8)
    }
}

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::query_value_zbuf::QueryValueZbufOwned;
/// What `QueryExtEntryIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait QueryExtEntryStorage: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufStorage> QueryExtEntryStorage for S {}

/// What `QueryExtEntryIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `QueryExtEntry` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait QueryExtEntryLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufLentStorage> QueryExtEntryLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside QueryExtEntryStorage: how it stores each field of that frame.
#[allow(dead_code)]
pub trait QueryExtEntryFrom<'f>: QueryExtEntryStorage + super::query_value_zbuf::QueryValueZbufFrom<'f> {}

impl<'f, S: QueryExtEntryStorage + super::query_value_zbuf::QueryValueZbufFrom<'f>> QueryExtEntryFrom<'f> for S {}

// `QueryExtEntryIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `QueryExtEntry<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `QueryExtEntryOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct QueryExtEntryIn<S: QueryExtEntryStorage> {
    pub header: u8,
    pub body: QueryExtEntryVariantIn<S>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type QueryExtEntry<'a> = QueryExtEntryIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type QueryExtEntryOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = QueryExtEntryIn<S>;

impl<S: QueryExtEntryStorage> Default for QueryExtEntryIn<S> {
    fn default() -> Self {
        Self {
            header: Default::default(),
            body: Default::default(),
        }
    }
}

// RFC §synth-5-B variant primitive: discriminated-union body for the
// codec's tag-field suffix. Each arm wraps an imported codec's decoded
// value; the optional Default arm preserves the runtime tag value
// alongside its catch-all body.
//
// Variant arms wrap distinct body codecs whose stored forms differ in
// field count and size, so the tagged union is inherently size-disparate.
// The lint's only remedy is boxing the large arm, which adds an
// indirection (and allocation) the generated decode path does not need —
// and which the non-allocating storage profile could not take at all.
// The size spread is the deliberate tagged-union trade-off.
#[allow(clippy::large_enum_variant)]
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum QueryExtEntryVariantIn<S: QueryExtEntryStorage> {
    CodecZenohExtUnit(ExtUnit),
    CodecZenohExtZint(ExtZint),
    CodecZenohQueryValueZbuf(QueryValueZbufOwned<S>),
    Default {
        tag: QueryExtEntryUnknownTag,
        body: ExtUnit,
    },
}

#[allow(dead_code)]
pub type QueryExtEntryVariant<'a> = QueryExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'a>>;

#[allow(dead_code)]
pub type QueryExtEntryOwnedVariant<S = ::sce_forge_runtime::codec::DefaultStorage> = QueryExtEntryVariantIn<S>;

impl<S: QueryExtEntryStorage> Default for QueryExtEntryVariantIn<S> {
    fn default() -> Self {
        // RFC variant-default-uniformity: pick the declared default
        // arm (`<sce:arm default="true"/>`) so a freshly-constructed
        // envelope round-trips byte-exactly through `encode() ->
        // decode()` — pairs with the inner codec's `<sce:flag value=>`
        // -baked `Default::default()` to close the dispatch loop.
        Self::CodecZenohExtUnit(ExtUnit::default())
    }
}

#[allow(dead_code)]
impl<S: QueryExtEntryStorage> QueryExtEntryIn<S> {
    /// Construct an instance with every field at its own type's
    /// [`Default`]. Generated procedure_l2 code stores codec instances
    /// as owned members and needs an infallible constructor to
    /// initialize them before any `encode()` or `decode()` call. An
    /// enum-typed field starts at the first variant its document
    /// declares, not at the carrier's zero: a closed set does not hold
    /// a value it never declared.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`. On success the cursor advances
    /// past the consumed bytes; on a refusal it does not move, so a caller that
    /// receives `NeedMoreBytes` reads the frame again from the same place once
    /// more bytes have arrived (RFC §synth-5-B L494-519, docs/adr/0128).
    pub fn decode<'f>(cursor: &mut SceCursor<'f>, after_shm: u8) -> Result<Self, CodecError> where S: QueryExtEntryFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out, after_shm)?;
        Ok(_out)
    }

    /// Decode the next frame from `cursor` into `_out`: the bytes, the bounds
    /// and the errors of [`Self::decode`], with each bounded list and embedded
    /// body built in the field where it will live.
    ///
    /// `decode` returns its value, and a `heapless::Vec` moves by copying its
    /// whole declared capacity, so every hop a decoded list takes on the way
    /// up (the struct literal, `Ok(..)`, a variant wrapper, the caller's own
    /// binding) copies the declared maximum however few entries the wire held.
    /// A caller on a path where that shows decodes into a destination it owns.
    ///
    /// A field past what the profile holds is read on and not held, and the
    /// frame is refused with `CapacityExceeded` only once it is read whole and
    /// every refusal of its own has had its turn (docs/adr/0077 §7), so this
    /// node and one that holds more refuse a malformed frame alike. On `Err`,
    /// `_out` holds the fields decoded so far and is not to be read; each of
    /// them holds what its type says.
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self, after_shm: u8) -> Result<(), CodecError> where S: QueryExtEntryFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, after_shm))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self, after_shm: u8) where S: QueryExtEntryFrom<'f> {
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = after_shm;
        // Decode fixed prefix (RFC §synth-5-B variant primitive: fields
        // sit before the variant suffix on the wire).
        let raw = cursor.take_array::<1>();
        let header = raw[0];
        // Dispatch on the tag field; each arm reads its body codec from the
        // reader where `_out.body` holds it, so no arm body is returned up
        // through the variant wrapper (docs/adr/0049). An arm is installed,
        // holding its body's default, only where `_out.body` holds another
        // arm: a destination that holds the arm already, as one a caller
        // reads frame after frame into does, is read into as it is, every
        // field of the body written by its read (docs/adr/0128). The default
        // arm (when declared) carries the runtime tag value so encode can
        // round-trip it back onto the wire.
        match (header >> 5) & 0x03 {
            0u8 => {
                if !matches!(_out.body, QueryExtEntryVariantIn::CodecZenohExtUnit(_)) {
                    _out.body = QueryExtEntryVariantIn::CodecZenohExtUnit(ExtUnit::default());
                }
                if let QueryExtEntryVariantIn::CodecZenohExtUnit(_b) = &mut _out.body {
                    ExtUnit::read_into(cursor, _b);
                }
            }
            1u8 => {
                if !matches!(_out.body, QueryExtEntryVariantIn::CodecZenohExtZint(_)) {
                    _out.body = QueryExtEntryVariantIn::CodecZenohExtZint(ExtZint::default());
                }
                if let QueryExtEntryVariantIn::CodecZenohExtZint(_b) = &mut _out.body {
                    ExtZint::read_into(cursor, _b);
                }
            }
            2u8 => {
                if !matches!(_out.body, QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_)) {
                    _out.body = QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(QueryValueZbufOwned::<S>::default());
                }
                if let QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_b) = &mut _out.body {
                    QueryValueZbufOwned::<S>::read_into(cursor, _b, after_shm);
                }
            }
            other => {
                if let QueryExtEntryVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = QueryExtEntryUnknownTag(other);
                } else {
                    _out.body = QueryExtEntryVariantIn::Default {
                        tag: QueryExtEntryUnknownTag(other),
                        body: ExtUnit::default(),
                    };
                }
                if let QueryExtEntryVariantIn::Default { body: _b, .. } = &mut _out.body {
                    ExtUnit::read_into(cursor, _b);
                }
            }
        }
        _out.header = header;

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>, after_shm: u8) -> Self where S: QueryExtEntryFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, after_shm);
        _out
    }

    // RFC §synth-5-B flags primitive: per-bit-range accessors over
    // the carrier field. Single-bit (width=1) reads as bool; multi-bit
    // (width>=2) reads as the smallest unsigned integer that fits the
    // range. Setters mask + shift on the way in so out-of-range
    // callers can't corrupt sibling bits. Wire layout is unchanged —
    // the carrier still occupies its declared bytes.
    pub fn ext_id(&self) -> u8 {
        self.header & 0x0F
    }

    pub fn set_ext_id(&mut self, v: u8) {
        self.header = (self.header & !0x0F) | (v & 0x0F);
    }

    pub fn m(&self) -> bool {
        (self.header & 0x10) != 0
    }

    pub fn set_m(&mut self, v: bool) {
        if v {
            self.header |= 0x10;
        } else {
            self.header &= !0x10;
        }
    }

    pub fn enc(&self) -> u8 {
        (self.header >> 5) & 0x03
    }

    pub fn set_enc(&mut self, v: u8) {
        self.header = (self.header & !0x60) | ((v & 0x03) << 5);
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

    pub fn set_z(&mut self, v: bool) {
        if v {
            self.header |= 0x80;
        } else {
            self.header &= !0x80;
        }
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryExtEntryWire::encode_source(self, w)
    }

    /// Heap-backed convenience facade. It reserves nothing, since the
    /// largest frame passes `u32` (docs/adr/0077 §7), and delegates to
    /// `encode` over a
    /// `VecSink`, and returns the freshly-encoded bytes: the encode refuses
    /// no value and the vector cannot run out of room. Callers targeting
    /// zero-alloc hot paths should call `encode` directly against a
    /// caller-owned sink.
    ///
    /// Gated on the `alloc` feature — `VecSink` lives behind the
    /// same gate (see `backends/rust/forge-runtime/src/codec.rs`). MCU /
    /// `no_std` builds without `alloc` only see the sink-based
    /// primary `encode`.
    #[cfg(feature = "alloc")]
    pub fn encode_to_vec(&self) -> Vec<u8> {
        let mut _sce_v: Vec<u8> = Vec::new();
        let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
        _sce_v
    }
}

/// The arm of `QueryExtEntry`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `QueryExtEntry` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum QueryExtEntryVariantSource<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, D: ?Sized> {
    CodecZenohExtUnit(&'s A0),
    CodecZenohExtZint(&'s A1),
    CodecZenohQueryValueZbuf(&'s A2),
    Default { tag: QueryExtEntryUnknownTag, body: &'s D },
}

impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, D: ?Sized> QueryExtEntryVariantSource<'s, A0, A1, A2, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohExtUnit(_) => 0,
            Self::CodecZenohExtZint(_) => 1,
            Self::CodecZenohQueryValueZbuf(_) => 2,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

/// Flags of `QueryExtEntry` a parent sets in place of the ones a value presents:
/// the end flag of a chain whose entries are `QueryExtEntry`, which the chain
/// derives from where an entry stands.
#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct QueryExtEntryOverrides {
    /// The `M` flag of `header`, when a parent sets it.
    pub header_m: Option<bool>,
    /// The `Z` flag of `header`, when a parent sets it.
    pub header_z: Option<bool>,
}

#[allow(dead_code)]
impl QueryExtEntryOverrides {
    /// Sets `M` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_m(value: bool) -> Self {
        Self { header_m: Some(value), ..Self::default() }
    }

    /// Sets `Z` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_z(value: bool) -> Self {
        Self { header_z: Some(value), ..Self::default() }
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `QueryExtEntry` says beside the arm of its variant: its
/// presented fields. A length, a count or the flag a gated field is
/// announced by is not among them; the encode computes those from what
/// is. The entry of an arm (`QueryExtEntryWire::encode_{arm}`) reads them here
/// and the arm's body apart (docs/adr/0171).
pub trait QueryExtEntryEnvelopeSource {
    /// The `header` field.
    fn header(&self) -> u8;
}

/// What a value of `QueryExtEntry` says: its presented fields
/// ([`QueryExtEntryEnvelopeSource`]) and the arm of its variant it holds. A length, a
/// count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is
/// ([`QueryExtEntryWire::encode_source`]).
pub trait QueryExtEntrySource: QueryExtEntryEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> QueryExtEntryVariantSource<'_, impl super::ext_unit::ExtUnitSource, impl super::ext_zint::ExtZintSource, impl super::query_value_zbuf::QueryValueZbufSource, impl super::ext_unit::ExtUnitSource>;
}

impl<T: QueryExtEntryEnvelopeSource + ?Sized> QueryExtEntryEnvelopeSource for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
}

impl<T: QueryExtEntrySource + ?Sized> QueryExtEntrySource for &T {
    fn body(&self) -> QueryExtEntryVariantSource<'_, impl super::ext_unit::ExtUnitSource, impl super::ext_zint::ExtZintSource, impl super::query_value_zbuf::QueryValueZbufSource, impl super::ext_unit::ExtUnitSource> {
        (**self).body()
    }
}

/// The arm of `QueryExtEntry`'s variant that QueryExtEntryParts holds.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub enum QueryExtEntryPartsBody<'a> {
    CodecZenohExtUnit(&'a super::ext_unit::ExtUnitParts),
    CodecZenohExtZint(&'a super::ext_zint::ExtZintParts),
    CodecZenohQueryValueZbuf(&'a super::query_value_zbuf::QueryValueZbufParts<'a>),
    /// The tag the grammar could not name, and the body it holds.
    Default { tag: QueryExtEntryUnknownTag, body: &'a super::ext_unit::ExtUnitParts },
}

/// A value of `QueryExtEntry` held in the types a caller already has: a source
/// ([`QueryExtEntrySource`]) whose lists are slices within their bounds and whose
/// bodies are references.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct QueryExtEntryParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The arm of the variant this value holds.
    pub body: QueryExtEntryPartsBody<'a>,
}

/// The fields of [`QueryExtEntryParts`] beside the arm of the variant, in the same
/// types: a source of what a value of `QueryExtEntry` says beside its arm
/// ([`QueryExtEntryEnvelopeSource`]), which the entry of an arm is handed with that
/// arm's body (docs/adr/0171).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct QueryExtEntryEnvelopeParts {
    /// The `header` field.
    pub header: u8,
}

impl<'a> QueryExtEntryEnvelopeSource for QueryExtEntryParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<'a> QueryExtEntrySource for QueryExtEntryParts<'a> {
    fn body(&self) -> QueryExtEntryVariantSource<'_, impl super::ext_unit::ExtUnitSource, impl super::ext_zint::ExtZintSource, impl super::query_value_zbuf::QueryValueZbufSource, impl super::ext_unit::ExtUnitSource> {
        match &self.body {
            QueryExtEntryPartsBody::CodecZenohExtUnit(_b) => QueryExtEntryVariantSource::CodecZenohExtUnit(*_b),
            QueryExtEntryPartsBody::CodecZenohExtZint(_b) => QueryExtEntryVariantSource::CodecZenohExtZint(*_b),
            QueryExtEntryPartsBody::CodecZenohQueryValueZbuf(_b) => QueryExtEntryVariantSource::CodecZenohQueryValueZbuf(*_b),
            QueryExtEntryPartsBody::Default { tag, body } => QueryExtEntryVariantSource::Default { tag: *tag, body: *body },
        }
    }
}

impl QueryExtEntryEnvelopeSource for QueryExtEntryEnvelopeParts {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<S: QueryExtEntryStorage> QueryExtEntryEnvelopeSource for QueryExtEntryOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<S: QueryExtEntryStorage> QueryExtEntrySource for QueryExtEntryOwned<S> {
    fn body(&self) -> QueryExtEntryVariantSource<'_, impl super::ext_unit::ExtUnitSource, impl super::ext_zint::ExtZintSource, impl super::query_value_zbuf::QueryValueZbufSource, impl super::ext_unit::ExtUnitSource> {
        match &self.body {
            QueryExtEntryOwnedVariant::CodecZenohExtUnit(_b) => QueryExtEntryVariantSource::CodecZenohExtUnit(_b),
            QueryExtEntryOwnedVariant::CodecZenohExtZint(_b) => QueryExtEntryVariantSource::CodecZenohExtZint(_b),
            QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b) => QueryExtEntryVariantSource::CodecZenohQueryValueZbuf(_b),
            QueryExtEntryOwnedVariant::Default { tag, body } => QueryExtEntryVariantSource::Default { tag: *tag, body },
        }
    }
}

impl<'a> QueryExtEntryEnvelopeSource for QueryExtEntryView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<'a> QueryExtEntrySource for QueryExtEntryView<'a> {
    fn body(&self) -> QueryExtEntryVariantSource<'_, impl super::ext_unit::ExtUnitSource, impl super::ext_zint::ExtZintSource, impl super::query_value_zbuf::QueryValueZbufSource, impl super::ext_unit::ExtUnitSource> {
        match &self.body {
            QueryExtEntryViewVariant::CodecZenohExtUnit(_b) => QueryExtEntryVariantSource::CodecZenohExtUnit(_b),
            QueryExtEntryViewVariant::CodecZenohExtZint(_b) => QueryExtEntryVariantSource::CodecZenohExtZint(_b),
            QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(_b) => QueryExtEntryVariantSource::CodecZenohQueryValueZbuf(_b),
            QueryExtEntryViewVariant::Default { tag, body } => QueryExtEntryVariantSource::Default { tag: *tag, body },
        }
    }
}

/// The codec `QueryExtEntry` itself: what writes a value read through
/// [`QueryExtEntrySource`], holding no value and naming no storage profile. Every
/// form of the value, a parent and a view write through it, so a profile
/// that cannot hold some field is never asked for here (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryExtEntryWire;

#[allow(dead_code)]
impl QueryExtEntryWire {
    /// Encode what `src` says into the caller-owned sink: the bytes
    /// `QueryExtEntry::encode` writes for the value it holds, read through
    /// [`QueryExtEntrySource`]. A length, a count or a gate flag is computed from what
    /// `src` presents. Every value `src` can present has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_source<S: QueryExtEntrySource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_source(src, w)
    }

    /// The flag-input `after_shm` that `src` says: the input the arm it holds says, and `None` from an arm that does not read it.
    /// A parent hands the decode this bit and derives it from here for the
    /// encode.
    pub fn input_after_shm<S: QueryExtEntrySource + ?Sized>(src: &S) -> Option<bool> {
        match QueryExtEntrySource::body(src) { QueryExtEntryVariantSource::CodecZenohQueryValueZbuf(_b) => Some(super::query_value_zbuf::QueryValueZbufWire::input_after_shm(_b)), _ => None, }
    }

    /// The tag of the arm `src` holds ([`QueryExtEntryVariantSource::tag`]).
    pub fn tag_of<S: QueryExtEntrySource + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_source`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_source<S: QueryExtEntrySource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_source_in(src, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_source`] with the flags a parent sets in place of the
    /// ones `src` presents.
    #[doc(hidden)]
    pub fn write_source_in<S: QueryExtEntrySource + ?Sized, K: SceSink>(src: &S, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = src.body().tag();
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        match src.body() {
            QueryExtEntryVariantSource::CodecZenohExtUnit(_b) => super::ext_unit::ExtUnitWire::write_source(_b, w)?,
            QueryExtEntryVariantSource::CodecZenohExtZint(_b) => super::ext_zint::ExtZintWire::write_source(_b, w)?,
            QueryExtEntryVariantSource::CodecZenohQueryValueZbuf(_b) => super::query_value_zbuf::QueryValueZbufWire::write_source(_b, w)?,
            QueryExtEntryVariantSource::Default { body: _b, .. } => super::ext_unit::ExtUnitWire::write_source(_b, w)?,
        }
        Ok(())
    }

    /// The bytes [`Self::write_source`] writes for `src`, counted with
    /// nothing written.
    #[doc(hidden)]
    pub fn count_source<S: QueryExtEntrySource + ?Sized>(src: &S) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_source(src, &mut _c);
        _c.len()
    }

    /// Encode what `src` says beside the arm and `body`, the body of
    /// the arm `QueryExtEntryVariantSource::CodecZenohExtUnit`, into the caller-owned sink: the bytes
    /// [`Self::encode_source`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_unit<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_unit(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_unit`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_unit<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_unit_in(src, body, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_codec_zenoh_ext_unit`] with the flags a parent sets in place of the
    /// ones `src` presents.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_unit_in<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = 0;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::ext_unit::ExtUnitWire::write_source(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_unit`] writes for `src` and `body`,
    /// counted with nothing written.
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_unit<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized>(src: &S, body: &B) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_codec_zenoh_ext_unit(src, body, &mut _c);
        _c.len()
    }

    /// Encode what `src` says beside the arm and `body`, the body of
    /// the arm `QueryExtEntryVariantSource::CodecZenohExtZint`, into the caller-owned sink: the bytes
    /// [`Self::encode_source`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_zint<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_zint::ExtZintSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zint(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_zint`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zint<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_zint::ExtZintSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zint_in(src, body, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_codec_zenoh_ext_zint`] with the flags a parent sets in place of the
    /// ones `src` presents.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zint_in<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_zint::ExtZintSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = 1;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::ext_zint::ExtZintWire::write_source(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_zint`] writes for `src` and `body`,
    /// counted with nothing written.
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_zint<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_zint::ExtZintSource + ?Sized>(src: &S, body: &B) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_codec_zenoh_ext_zint(src, body, &mut _c);
        _c.len()
    }

    /// Encode what `src` says beside the arm and `body`, the body of
    /// the arm `QueryExtEntryVariantSource::CodecZenohQueryValueZbuf`, into the caller-owned sink: the bytes
    /// [`Self::encode_source`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_query_value_zbuf<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::query_value_zbuf::QueryValueZbufSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_query_value_zbuf(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_query_value_zbuf`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_query_value_zbuf<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::query_value_zbuf::QueryValueZbufSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_query_value_zbuf_in(src, body, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_codec_zenoh_query_value_zbuf`] with the flags a parent sets in place of the
    /// ones `src` presents.
    #[doc(hidden)]
    pub fn write_codec_zenoh_query_value_zbuf_in<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::query_value_zbuf::QueryValueZbufSource + ?Sized, K: SceSink>(src: &S, body: &B, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = 2;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::query_value_zbuf::QueryValueZbufWire::write_source(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_query_value_zbuf`] writes for `src` and `body`,
    /// counted with nothing written.
    #[doc(hidden)]
    pub fn count_codec_zenoh_query_value_zbuf<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::query_value_zbuf::QueryValueZbufSource + ?Sized>(src: &S, body: &B) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_codec_zenoh_query_value_zbuf(src, body, &mut _c);
        _c.len()
    }

    /// Encode what `src` says beside the arm and `body`, the body of
    /// the default arm, whose tag is `tag`, into the caller-owned sink: the bytes
    /// [`Self::encode_source`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized, K: SceSink>(src: &S, tag: QueryExtEntryUnknownTag, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, tag, body, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized, K: SceSink>(src: &S, tag: QueryExtEntryUnknownTag, body: &B, w: &mut K) -> Result<(), K::Error> {
        Self::write_default_in(src, tag, body, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_default`] with the flags a parent sets in place of the
    /// ones `src` presents.
    #[doc(hidden)]
    pub fn write_default_in<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized, K: SceSink>(src: &S, tag: QueryExtEntryUnknownTag, body: &B, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = tag.get();
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::ext_unit::ExtUnitWire::write_source(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// counted with nothing written.
    #[doc(hidden)]
    pub fn count_default<S: QueryExtEntryEnvelopeSource + ?Sized, B: super::ext_unit::ExtUnitSource + ?Sized>(src: &S, tag: QueryExtEntryUnknownTag, body: &B) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_default(src, tag, body, &mut _c);
        _c.len()
    }
}

impl<S: QueryExtEntrySource + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for QueryExtEntryWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        Self::write_source(src, w)
    }
}

#[allow(dead_code)]
impl QueryExtEntryWire {
    /// The size of the frame [`Self::encode_source`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: QueryExtEntrySource + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: QueryExtEntrySource + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        Self::write_source(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `QueryExtEntryView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them.
#[allow(dead_code)]
pub trait QueryExtEntryHook<'f>: super::ext_unit::ExtUnitHook<'f> + super::ext_zint::ExtZintHook<'f> + super::query_value_zbuf::QueryValueZbufHook<'f> {}

impl<'f, H: ?Sized> QueryExtEntryHook<'f> for H where H: super::ext_unit::ExtUnitHook<'f> + super::ext_zint::ExtZintHook<'f> + super::query_value_zbuf::QueryValueZbufHook<'f> {}

/// How a list of `QueryExtEntry` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct QueryExtEntryWalk;

impl ::sce_forge_runtime::codec::ListWalk<1> for QueryExtEntryWalk {
    type Entry<'b> = QueryExtEntryView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 1]) -> Self::Entry<'b> {
        QueryExtEntryView::read_with(_r, _a[0], &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 1]) {  }
}

impl<'f, H: QueryExtEntryHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 1> for QueryExtEntryWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 1], _h: &mut H) -> Self::Entry<'f> {
        QueryExtEntryView::read_with(_r, _a[0], _h)
    }
}

// `QueryExtEntryView` is what a decode of `QueryExtEntry` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `QueryExtEntry` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `QueryExtEntry::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum QueryExtEntryViewVariant<'a> {
    CodecZenohExtUnit(ExtUnitView),
    CodecZenohExtZint(ExtZintView),
    CodecZenohQueryValueZbuf(QueryValueZbufView<'a>),
    Default {
        tag: QueryExtEntryUnknownTag,
        body: ExtUnitView,
    },
}

impl<'a> Default for QueryExtEntryViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohExtUnit(ExtUnitView::default())
    }
}

#[allow(dead_code)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct QueryExtEntryView<'a> {
    pub header: u8,
    pub body: QueryExtEntryViewVariant<'a>,
}

#[allow(dead_code)]
impl<'a> QueryExtEntryView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`QueryExtEntryIn::decode`], held as a view. On success the
    /// cursor advances past the consumed bytes; on a refusal it does not move.
    /// The view is the value its read builds, answered as it is: no default of
    /// it is made first and copied over (docs/adr/0137).
    pub fn decode(cursor: &mut SceCursor<'a>, after_shm: u8) -> Result<Self, CodecError> {
        cursor.read_frame(|cursor| Self::read(cursor, after_shm))
    }

    /// [`Self::decode`] into a destination the caller owns. On `Err`, `_out`
    /// holds what the reads made of the frame and is not to be read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self, after_shm: u8) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| *_out = Self::read(cursor, after_shm))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view built
    /// once from what its reads return (docs/adr/0128): a view is a value of a
    /// few words, so no field of it is written first with a default and then
    /// with what the frame says, and no arm's body is installed before it is
    /// read. Every read is total, each refusal is recorded in the reader and the
    /// first of them is the frame's verdict.
    pub fn read(cursor: &mut SceReader<'a>, after_shm: u8) -> Self {
        Self::read_with(cursor, after_shm, &mut ())
    }

    /// [`Self::read`], each entry of every chain the frame holds, this view's
    /// and those of every body it reads, shown to `_hook` right after the entry
    /// is read (docs/adr/0130). What the hook refuses is the frame's refusal.
    /// The hook is generic, so a read with `()` is [`Self::read`] itself. A
    /// view that embeds, dispatches to or lists this one reads it through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    #[inline(never)]
    pub fn read_with<H: QueryExtEntryHook<'a>>(cursor: &mut SceReader<'a>, after_shm: u8, _hook: &mut H) -> Self {
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = after_shm;
        // Decode fixed prefix (RFC §synth-5-B variant primitive: fields
        // sit before the variant suffix on the wire).
        let raw = cursor.take_array::<1>();
        let header = raw[0];
        // Dispatch on the tag field; each arm reads its body's view as a value
        // from the reader and is made of it once, so no arm is installed
        // holding a default body before its body is read (docs/adr/0128). The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        let body = match (header >> 5) & 0x03 {
            0u8 => QueryExtEntryViewVariant::CodecZenohExtUnit(ExtUnitView::read_with(cursor, _hook)),
            1u8 => QueryExtEntryViewVariant::CodecZenohExtZint(ExtZintView::read_with(cursor, _hook)),
            2u8 => QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(QueryValueZbufView::read_with(cursor, after_shm, _hook)),
            other => QueryExtEntryViewVariant::Default {
                tag: QueryExtEntryUnknownTag(other),
                body: ExtUnitView::read_with(cursor, _hook),
            },
        };
        Self {
            header,
            body,
        }

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_with`]); the frame's verdict is the first refusal, the
    /// hook's among them.
    pub fn decode_with<H: QueryExtEntryHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, after_shm: u8, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| *_out = Self::read_with(cursor, after_shm, hook))
    }

    /// [`Self::read`] into a destination the caller owns.
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self, after_shm: u8) {
        *_out = Self::read(cursor, after_shm);
    }

    /// Fill `_out`, the builder form [`QueryExtEntryIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut QueryExtEntryIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: QueryExtEntryLentStorage {
        _out.header = self.header;
        match &self.body {
            QueryExtEntryViewVariant::CodecZenohExtUnit(_b) => {
                _out.body = QueryExtEntryVariantIn::CodecZenohExtUnit(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohExtUnit(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            QueryExtEntryViewVariant::CodecZenohExtZint(_b) => {
                _out.body = QueryExtEntryVariantIn::CodecZenohExtZint(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohExtZint(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(_b) => {
                _out.body = QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            QueryExtEntryViewVariant::Default { tag, body } => {
                _out.body = QueryExtEntryVariantIn::Default {
                    tag: *tag,
                    body: Default::default(),
                };
                if let QueryExtEntryVariantIn::Default { body: _o, .. } = &mut _out.body {
                    body.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`QueryExtEntryIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        QueryExtEntryWire::encode_source(self, w)
    }

    /// Heap-backed convenience facade over [`Self::encode`], which refuses no
    /// value (docs/adr/0065).
    #[cfg(feature = "alloc")]
    pub fn encode_to_vec(&self) -> Vec<u8> {
        let mut _sce_v: Vec<u8> = Vec::new();
        let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
        _sce_v
    }

    pub fn ext_id(&self) -> u8 {
        self.header & 0x0F
    }

    pub fn m(&self) -> bool {
        (self.header & 0x10) != 0
    }

    pub fn enc(&self) -> u8 {
        (self.header >> 5) & 0x03
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

// ── Owned projection (storage-parameterised native form) ─────────────
// `QueryExtEntry<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `QueryExtEntryOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `QueryExtEntryOwned<Heap>` holds growable
// containers with the declared capacities advisory, `QueryExtEntryOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `QueryExtEntryOwned` alone is the build's
// default profile. Because the non-allocating profile is a *type*, this mirror
// carries no `alloc` gate at all — a list- or embed-bearing codec has an owned
// form on the heap-free tier too, and a heap-capable consumer can still pin a
// value to storage that is guaranteed not to allocate.
//
// `try_into_owned` is the fallible direction (one `?` per profile: on the
// growable profile the copy cannot fail, on the inline profile it enforces
// each declared bound); `try_as_borrowed` re-borrows any profile back
// into the single borrowed view that owns `encode`; `transcode_in` moves a
// value between profiles as a checked projection rather than a re-decode.
//
// Decoding picks the profile from the call (`try_into_owned_in::<Inline>()`).
// Hand-assembling one instead names it on the value or its binding —
// `let v: QueryExtEntryOwned = QueryExtEntryOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> QueryExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtEntryLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: QueryExtEntryFrom<'a>>(self) -> Result<QueryExtEntryOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohExtUnit(_b) => QueryExtEntryOwnedVariant::CodecZenohExtUnit(_b),
            Self::CodecZenohExtZint(_b) => QueryExtEntryOwnedVariant::CodecZenohExtZint(_b),
            Self::CodecZenohQueryValueZbuf(_b) => QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b.try_into_owned_in::<S>()?),
            Self::Default { tag, body } => QueryExtEntryOwnedVariant::Default { tag, body },
        })
    }

    /// The same projection at the build's default storage profile.
    pub fn try_into_owned(self) -> Result<QueryExtEntryOwnedVariant, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: QueryExtEntryStorage> QueryExtEntryOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn try_as_borrowed(&self) -> Result<QueryExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
        let mut _out = Default::default();
        self.try_as_borrowed_into(&mut _out)?;
        Ok(_out)
    }

    /// [`Self::try_as_borrowed`] into a destination the caller
    /// owns: the active arm is installed in `_out` holding its body's default
    /// and that body is projected where it sits, so the arm body is never
    /// returned up through the variant wrapper.
    ///
    /// A bounded list moves by copying its whole declared capacity, so a
    /// projection that returns one copies the declared maximum at every layer
    /// it passes through. A caller on a path where that shows projects into a
    /// destination it owns. On `Err`, `_out` holds what was projected so far.
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut QueryExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        match self {
            QueryExtEntryOwnedVariant::CodecZenohExtUnit(_b) => {
                *_out = QueryExtEntryVariantIn::CodecZenohExtUnit(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohExtUnit(_o) = _out {
                    *_o = _b.clone();
                }
            }
            QueryExtEntryOwnedVariant::CodecZenohExtZint(_b) => {
                *_out = QueryExtEntryVariantIn::CodecZenohExtZint(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohExtZint(_o) = _out {
                    *_o = _b.clone();
                }
            }
            QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b) => {
                *_out = QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            QueryExtEntryOwnedVariant::Default { tag, body } => {
                *_out = QueryExtEntryVariantIn::Default { tag: *tag, body: Default::default() };
                if let QueryExtEntryVariantIn::Default { body: _o, .. } = _out {
                    *_o = body.clone();
                }
            }
        }
        Ok(())
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `QueryExtEntry<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> QueryExtEntryIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtEntryLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`QueryExtEntryOwned`] held in the given storage profile. Call at
    /// a decode boundary when the decoded value must outlive the input
    /// buffer — stored in a long-lived enum, moved across an async task, or
    /// inserted by value into a bounded-collection.
    ///
    /// Fallible for profile uniformity. Every value of this type is within
    /// each declared bound, since its lists, bytes and text hold their bounds
    /// in their types (docs/adr/0077 §3), and the inline and growable profiles
    /// hold each field at its bound, so the projection does not fail on them.
    /// A profile whose capacity is below a bound raises
    /// `CodecError::CapacityExceeded` for a value it cannot hold.
    pub fn try_into_owned_in<S: QueryExtEntryFrom<'a>>(self) -> Result<QueryExtEntryOwned<S>, CodecError> {
        Ok(QueryExtEntryOwned {
            header: self.header,
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<QueryExtEntryOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: QueryExtEntryStorage> QueryExtEntryOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<QueryExtEntryIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
        let mut _out = Default::default();
        self.try_as_borrowed_into(&mut _out)?;
        Ok(_out)
    }

    /// [`Self::try_as_borrowed`] into a destination the caller owns, each
    /// bounded list and embedded body projected in the field where it sits.
    ///
    /// A bounded list moves by copying its whole declared capacity, so a
    /// projection that returns one copies the declared maximum at every layer
    /// it passes through (the optional wrapper, the borrowed struct, the
    /// variant, the caller's binding), however few entries the list holds. A
    /// caller on a path where that shows projects into a destination it owns,
    /// then encodes from it. On `Err`, `_out` holds what was projected so far
    /// and is not to be read.
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut QueryExtEntryIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        _out.header = self.header;
        self.body.try_as_borrowed_into(&mut _out.body)?;
        Ok(())
    }

    /// Move this value to a different storage profile — growable to inline
    /// when handing it to a path that must not allocate, or inline to
    /// growable when it is leaving that path.
    ///
    /// A checked projection through the borrowed view, not a re-decode: the
    /// bytes are copied once and every destination capacity is enforced, so
    /// a value that cannot fit the target profile is rejected here rather
    /// than truncated.
    pub fn transcode_in<D: for<'x> QueryExtEntryFrom<'x>>(&self) -> Result<QueryExtEntryOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `QueryExtEntry` asks of a storage profile
/// beside QueryExtEntryStorage: that it is an origin profile, and
/// that each byte string and text of `QueryExtEntry` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait QueryExtEntryOrigin: QueryExtEntryStorage + ::sce_forge_runtime::codec::OriginStorage + super::query_value_zbuf::QueryValueZbufOrigin {}

impl<S: QueryExtEntryStorage + ::sce_forge_runtime::codec::OriginStorage + super::query_value_zbuf::QueryValueZbufOrigin> QueryExtEntryOrigin for S {}

#[allow(dead_code)]
impl<'a, D> QueryExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtEntryLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: QueryExtEntryOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<QueryExtEntryOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohExtUnit(_b) => QueryExtEntryOwnedVariant::CodecZenohExtUnit(_b),
            Self::CodecZenohExtZint(_b) => QueryExtEntryOwnedVariant::CodecZenohExtZint(_b),
            Self::CodecZenohQueryValueZbuf(_b) => QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default { tag, body } => QueryExtEntryOwnedVariant::Default { tag, body },
        })
    }
}

#[allow(dead_code)]
impl<'a, D> QueryExtEntryIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtEntryLentStorage {
    /// Project this borrowed view into an owned [`QueryExtEntryOwned`]
    /// whose byte and text containers are each built from the slice AND
    /// `origin`, the buffer the view was decoded from, by the
    /// container the profile holds that field in. A container that shares
    /// that buffer refers back to it instead of copying out of it; what the
    /// origin is, and what to do with a slice that does not come from it, is
    /// the profile's to say, field by field.
    ///
    /// `try_into_owned_in` stays the copying projection. Every codec this one
    /// embeds, repeats or dispatches to must have been generated with
    /// `--owned-origin` as well.
    pub fn try_into_owned_in_origin<S: QueryExtEntryOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<QueryExtEntryOwned<S>, CodecError> {
        Ok(QueryExtEntryOwned {
            header: self.header,
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}