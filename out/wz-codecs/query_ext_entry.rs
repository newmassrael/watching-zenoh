// SCE-MAP: query_ext_entry:29 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use sce_forge_runtime::codec::{CodecError, SceCursor, SceReader, SceSink};
// RFC §synth-5-B: `VecSink` and the heap-backed `encode_to_vec` facade
// exist where the runtime is built with its `alloc` feature (see
// `backends/rust/forge-runtime/src/codec.rs`). MCU / `no_std` consumers see
// only the sink-based primary `encode` + `SliceSink` paths. The runtime's
// `with_alloc!` reads that choice where the runtime is built, so this unit
// names no feature of the crate that includes it (docs/adr/0053, amendment
// of 2026-12-07).
sce_forge_runtime::with_alloc! {
    use sce_forge_runtime::__private::Vec;
    use sce_forge_runtime::codec::VecSink;
}

use super::query_value_zbuf::QueryValueZbufView;
use super::query_ext_body::QueryExtBodyView;

/// A tag `QueryExtEntry` names no arm for, which its default arm holds: a
/// value inside the 8 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
/// The tag leaves the bits 0x80 of its field out (`tag-except`,
/// docs/adr/0100 §1.1), so no tag of it sets one of them.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct QueryExtEntryUnknownTag(u8);

#[allow(dead_code)]
impl QueryExtEntryUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits,
    /// sets a bit the tag leaves out or is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            67 => None,
            _ if tag & 0x80 != 0 => None,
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
        ::sce_forge_runtime::codec::TagSpace::masked(255, 0x80, &[(67, 67)]);

    fn widened(self) -> u64 {
        u64::from(self.0)
    }

    fn from_admitted(tag: u64, _proof: ::sce_forge_runtime::codec::Admitted) -> Self {
        Self(tag as u8)
    }
}

/// The default arm of `QueryExtEntry`: a tag no arm names and the body it
/// holds, whose arm is chosen by the bits of `header.enc` inside the
/// tag (docs/adr/0100 §1.2). A pair is built by [`Self::new`], which
/// refuses a body whose arm is not the one those bits name, so no value
/// holds a tag and a body that disagree.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
#[derive(Copy)]
pub struct QueryExtEntryDefaultArm<B> {
    tag: QueryExtEntryUnknownTag,
    body: B,
}

#[allow(dead_code)]
impl<B> QueryExtEntryDefaultArm<B> {
    /// The tag the arm holds.
    pub const fn tag(&self) -> QueryExtEntryUnknownTag {
        self.tag
    }

    /// The body the arm holds.
    pub const fn body(&self) -> &B {
        &self.body
    }

    /// The body, the pair given up.
    pub fn into_body(self) -> B {
        self.body
    }
}

#[allow(dead_code)]
impl<B: super::query_ext_body::QueryExtBodyForm> QueryExtEntryDefaultArm<B> {
    /// `tag` and `body` as the default arm's value, or `None` where the arm
    /// `body` holds is not the one the bits of `tag` name.
    pub fn new(tag: QueryExtEntryUnknownTag, body: B) -> Option<Self> {
        if super::query_ext_body::QueryExtBodyWire::tag_of(&body) == (tag.get() >> 5) & 0x3 {
            Some(Self { tag, body })
        } else {
            None
        }
    }
}

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::query_value_zbuf::QueryValueZbufOwned;
use super::query_ext_body::QueryExtBodyOwned;
/// What `QueryExtEntryIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait QueryExtEntryStorage: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufStorage + super::query_ext_body::QueryExtBodyStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufStorage + super::query_ext_body::QueryExtBodyStorage> QueryExtEntryStorage for S {}

/// What `QueryExtEntryIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `QueryExtEntry` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait QueryExtEntryLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufLentStorage + super::query_ext_body::QueryExtBodyLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::query_value_zbuf::QueryValueZbufLentStorage + super::query_ext_body::QueryExtBodyLentStorage> QueryExtEntryLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside QueryExtEntryStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (QueryExtEntryStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait QueryExtEntryFrom<'f>: QueryExtEntryStorage + super::query_value_zbuf::QueryValueZbufFrom<'f> + super::query_ext_body::QueryExtBodyFrom<'f> {
    /// Read a `QueryExtEntryIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, after_shm: u8) -> QueryExtEntryIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut QueryExtEntryIn<Self>, after_shm: u8)
    where
        Self: Sized;
}

impl<'f, S: QueryExtEntryStorage + super::query_value_zbuf::QueryValueZbufFrom<'f> + super::query_ext_body::QueryExtBodyFrom<'f>> QueryExtEntryFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, after_shm: u8) -> QueryExtEntryIn<S> {
        QueryExtEntryIn::<S>::read(cursor, after_shm)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut QueryExtEntryIn<S>, after_shm: u8) {
        QueryExtEntryIn::<S>::read_into(cursor, out, after_shm);
    }
}

/// What a table of `QueryExtEntryIn`, or of a codec it holds, asks of a
/// storage profile beside QueryExtEntryStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait QueryExtEntryStated: QueryExtEntryStorage + ::sce_forge_runtime::table::StatedProfile + super::query_value_zbuf::QueryValueZbufStated + super::query_ext_body::QueryExtBodyStated {}

impl<S: QueryExtEntryStorage + ::sce_forge_runtime::table::StatedProfile + super::query_value_zbuf::QueryValueZbufStated + super::query_ext_body::QueryExtBodyStated> QueryExtEntryStated for S {}

/// What an encode of `QueryExtEntryIn` asks of a storage profile beside
/// QueryExtEntryStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (QueryExtEntryStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait QueryExtEntryWrite: QueryExtEntryStorage + super::query_value_zbuf::QueryValueZbufWrite + super::query_ext_body::QueryExtBodyWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &QueryExtEntryIn<Self>, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: QueryExtEntryStorage + super::query_value_zbuf::QueryValueZbufWrite + super::query_ext_body::QueryExtBodyWrite> QueryExtEntryWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &QueryExtEntryIn<S>, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        QueryExtEntryWire::write_printed_in(value, w, over)
    }
}
// `QueryExtEntryIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `QueryExtEntry<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `QueryExtEntryOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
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
    CodecZenohQueryValueZbuf(QueryValueZbufOwned<S>),
    Default(QueryExtEntryDefaultArm<QueryExtBodyOwned<S>>),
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
        Self::CodecZenohQueryValueZbuf(QueryValueZbufOwned::<S>::default())
    }
}

// `QueryExtEntry` is not a table of its value's layout (docs/adr/0180, D1):
// its caller hands it flag inputs, which no table reads, so every build reads and writes it by its printed body.

// `QueryExtEntry` by the size model (docs/adr/0203): printed: no table states it, since its caller hands it flag inputs, which no table reads.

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
    /// more bytes have arrived (RFC §synth-5-B, docs/adr/0128).
    pub fn decode<'f>(cursor: &mut SceCursor<'f>, after_shm: u8) -> Result<Self, CodecError> where S: QueryExtEntryFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out, after_shm)?;
        Ok(_out)
    }

    /// Decode the next frame from `cursor` into `_out`: the bytes, the bounds
    /// and the errors of [`Self::decode`], with each bounded list and embedded
    /// body built in the field where it will live.
    ///
    /// `decode` returns its value, and an inline list moves by copying its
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
        let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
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
        match header & 0x7F {
            67u8 => {
                if !matches!(_out.body, QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_)) {
                    _out.body = QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(QueryValueZbufOwned::<S>::default());
                }
                if let QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_b) = &mut _out.body {
                    QueryValueZbufOwned::<S>::read_into(cursor, _b, after_shm);
                }
            }
            other => {
                if let QueryExtEntryVariantIn::Default(QueryExtEntryDefaultArm { tag, .. }) = &mut _out.body {
                    *tag = QueryExtEntryUnknownTag(other);
                } else {
                    _out.body = QueryExtEntryVariantIn::Default(QueryExtEntryDefaultArm {
                        tag: QueryExtEntryUnknownTag(other),
                        body: QueryExtBodyOwned::<S>::default(),
                    });
                }
                if let QueryExtEntryVariantIn::Default(QueryExtEntryDefaultArm { body: _b, .. }) = &mut _out.body {
                    QueryExtBodyOwned::<S>::read_into(cursor, _b, (header >> 5) & 0x3);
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
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: QueryExtEntryWrite {
        QueryExtEntryWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade. It reserves nothing, since the
        /// codec has no largest frame or one past `u32` (docs/adr/0077 §7), and
        /// delegates to `encode` over a
        /// `VecSink`, and returns the freshly-encoded bytes: the encode refuses
        /// no value and the vector cannot run out of room. Callers targeting
        /// zero-alloc hot paths should call `encode` directly against a
        /// caller-owned sink.
        ///
        /// Present exactly where `sce-forge-runtime` is built with its `alloc`
        /// feature, as `VecSink` is: the runtime's `with_alloc!` reads that
        /// choice, so the crate that includes this unit declares nothing for it
        /// (docs/adr/0053, amendment of 2026-12-07). `no_std` builds without
        /// `alloc` see only the sink-based primary `encode`.
        pub fn encode_to_vec(&self) -> Vec<u8> where S: QueryExtEntryWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `QueryExtEntry`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `QueryExtEntry` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum QueryExtEntryVariantForm<'s, A0: ?Sized, D: ?Sized> {
    CodecZenohQueryValueZbuf(&'s A0),
    Default(QueryExtEntryDefaultArm<&'s D>),
}

impl<'s, A0: ?Sized, D: ?Sized> QueryExtEntryVariantForm<'s, A0, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohQueryValueZbuf(_) => 67,
            Self::Default(QueryExtEntryDefaultArm { tag, .. }) => tag.get(),
        }
    }
}

/// Flags of `QueryExtEntry` a parent sets in place of the ones a value presents:
/// the end flag of a chain whose entries are `QueryExtEntry`, which the chain
/// derives from where an entry stands.
#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct QueryExtEntryOverrides {
    /// The `Z` flag of `header`, when a parent sets it.
    pub header_z: Option<bool>,
}

#[allow(dead_code)]
impl QueryExtEntryOverrides {
    /// Sets `Z` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_z(value: bool) -> Self {
        Self { header_z: Some(value), ..Self::default() }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `QueryExtEntry` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`QueryExtEntryWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`QueryExtEntrySource`], by filling the
/// parts ([`QueryExtEntryParts::of`]).
#[doc(hidden)]
pub trait QueryExtEntryEnvelopeForm: ::sce_forge_runtime::__private::Form {
    /// The `header` field.
    fn header(&self) -> u8;
}

/// The forms of `QueryExtEntry` its printed body writes: their fields
/// ([`QueryExtEntryEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`QueryExtEntrySource`], by filling the
/// parts ([`QueryExtEntryParts::of`]).
#[doc(hidden)]
pub trait QueryExtEntryForm: QueryExtEntryEnvelopeForm {
    /// The arm of the variant this value holds.
    fn body(&self) -> QueryExtEntryVariantForm<'_, impl super::query_value_zbuf::QueryValueZbufForm, impl super::query_ext_body::QueryExtBodyForm>;

    /// [`Self::write_form`] with the flags a parent sets in place of the
    /// ones the value holds.
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        self.write_form_in(w, &QueryExtEntryOverrides::default())
    }
}

impl<T: QueryExtEntryEnvelopeForm + ?Sized> QueryExtEntryEnvelopeForm for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
}

impl<T: QueryExtEntryForm + ?Sized> QueryExtEntryForm for &T {
    fn body(&self) -> QueryExtEntryVariantForm<'_, impl super::query_value_zbuf::QueryValueZbufForm, impl super::query_ext_body::QueryExtBodyForm> {
        (**self).body()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        (**self).write_form_in(w, over)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `QueryExtEntry` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`QueryExtEntryParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait QueryExtEntryEnvelopeSource {
    /// The `header` field.
    fn header(&self) -> u8;
}

/// What a value of `QueryExtEntry` says: its presented fields ([`QueryExtEntryEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait QueryExtEntrySource: QueryExtEntryEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> QueryExtEntryPartsBody<'_>;
}

/// The arm of `QueryExtEntry`'s variant that [`QueryExtEntryParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum QueryExtEntryPartsBody<'a> {
    CodecZenohQueryValueZbuf(super::query_value_zbuf::QueryValueZbufParts<'a>) = 0,
    /// The tag the grammar could not name, and the body it holds.
    Default(QueryExtEntryDefaultArm<super::query_ext_body::QueryExtBodyParts<'a>>) = 1,
}

/// A value of `QueryExtEntry` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct QueryExtEntryParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The arm of the variant this value holds.
    pub body: QueryExtEntryPartsBody<'a>,
}

/// The fields of [`QueryExtEntryParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct QueryExtEntryEnvelopeParts {
    /// The `header` field.
    pub header: u8,
}

impl<'a> ::sce_forge_runtime::__private::Form for QueryExtEntryParts<'a> {}

impl ::sce_forge_runtime::__private::Form for QueryExtEntryEnvelopeParts {}

impl<'a> QueryExtEntryEnvelopeForm for QueryExtEntryParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<'a> QueryExtEntryForm for QueryExtEntryParts<'a> {
    fn body(&self) -> QueryExtEntryVariantForm<'_, impl super::query_value_zbuf::QueryValueZbufForm, impl super::query_ext_body::QueryExtBodyForm> {
        match &self.body {
            QueryExtEntryPartsBody::CodecZenohQueryValueZbuf(_b) => QueryExtEntryVariantForm::CodecZenohQueryValueZbuf(_b),
            QueryExtEntryPartsBody::Default(QueryExtEntryDefaultArm { tag, body }) => QueryExtEntryVariantForm::Default(QueryExtEntryDefaultArm { tag: *tag, body }),
        }
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        QueryExtEntryWire::write_printed_in(self, w, over)
    }
}

impl QueryExtEntryEnvelopeForm for QueryExtEntryEnvelopeParts {
    fn header(&self) -> u8 {
        self.header
    }
}

#[allow(dead_code)]
impl<'a> QueryExtEntryParts<'a> {
    /// The parts of what `src` says, each accessor of [`QueryExtEntrySource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: QueryExtEntrySource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryExtEntryWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl QueryExtEntryEnvelopeParts {
    /// The parts of what `src` says, each accessor of [`QueryExtEntryEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: QueryExtEntryEnvelopeSource + ?Sized>(src: &S) -> Self {
        Self {
            header: src.header(),
        }
    }
}

#[allow(dead_code)]
impl<'a> QueryExtEntryParts<'a> {
    /// The least value of `QueryExtEntry`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        header: 0,
        body: QueryExtEntryPartsBody::Default(QueryExtEntryDefaultArm { tag: match QueryExtEntryUnknownTag::new(0) { Some(_t) => _t, None => panic!("a tag no arm names") }, body: <super::query_ext_body::QueryExtBodyParts<'a>>::VACANT }),
    };
}

impl<S: QueryExtEntryWrite> ::sce_forge_runtime::__private::Form for QueryExtEntryOwned<S> {}

impl<S: QueryExtEntryWrite> QueryExtEntryEnvelopeForm for QueryExtEntryOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<S: QueryExtEntryWrite> QueryExtEntryForm for QueryExtEntryOwned<S> {
    fn body(&self) -> QueryExtEntryVariantForm<'_, impl super::query_value_zbuf::QueryValueZbufForm, impl super::query_ext_body::QueryExtBodyForm> {
        match &self.body {
            QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b) => QueryExtEntryVariantForm::CodecZenohQueryValueZbuf(_b),
            QueryExtEntryOwnedVariant::Default(QueryExtEntryDefaultArm { tag, body }) => QueryExtEntryVariantForm::Default(QueryExtEntryDefaultArm { tag: *tag, body }),
        }
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        QueryExtEntryWire::write_printed_in(self, w, over)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for QueryExtEntryView<'a> {}

impl<'a> QueryExtEntryEnvelopeForm for QueryExtEntryView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<'a> QueryExtEntryForm for QueryExtEntryView<'a> {
    fn body(&self) -> QueryExtEntryVariantForm<'_, impl super::query_value_zbuf::QueryValueZbufForm, impl super::query_ext_body::QueryExtBodyForm> {
        match &self.body {
            QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(_b) => QueryExtEntryVariantForm::CodecZenohQueryValueZbuf(_b),
            QueryExtEntryViewVariant::Default(QueryExtEntryDefaultArm { tag, body }) => QueryExtEntryVariantForm::Default(QueryExtEntryDefaultArm { tag: *tag, body }),
        }
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        QueryExtEntryWire::write_printed_in(self, w, over)
    }
}

/// The codec `QueryExtEntry` itself: what writes a form of its value (its value,
/// its view or its parts, [`QueryExtEntryParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryExtEntryWire;

#[allow(dead_code)]
impl QueryExtEntryWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `QueryExtEntry::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: QueryExtEntryForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The flag-input `after_shm` that `src` says: the input the arm it holds says, and `None` from an arm that does not read it.
    /// A parent hands the decode this bit and derives it from here for the
    /// encode.
    pub fn input_after_shm<S: QueryExtEntryForm + ?Sized>(src: &S) -> Option<bool> {
        match QueryExtEntryForm::body(src) { QueryExtEntryVariantForm::CodecZenohQueryValueZbuf(_b) => Some(super::query_value_zbuf::QueryValueZbufWire::input_after_shm(_b)), _ => None, }
    }

    /// The tag of the arm `src` holds ([`QueryExtEntryVariantForm::tag`]).
    pub fn tag_of<S: QueryExtEntryForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: QueryExtEntryForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed_in(src, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_printed`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_printed_in<S: QueryExtEntryForm + ?Sized, K: SceSink>(src: &S, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header: u8 = src.body().tag();
        let mut _c_header: u8 = (src.header() & !0x7F) | _d_header;
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        ::sce_forge_runtime::cold::put_u8(w, _c_header)?;
        match src.body() {
            QueryExtEntryVariantForm::CodecZenohQueryValueZbuf(_b) => super::query_value_zbuf::QueryValueZbufForm::write_form(_b, w)?,
            QueryExtEntryVariantForm::Default(QueryExtEntryDefaultArm { body: _b, .. }) => super::query_ext_body::QueryExtBodyForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[inline]
    pub fn size_of<S: QueryExtEntryForm + ?Sized>(src: &S) -> usize {
        Self::size_of_in(src, &QueryExtEntryOverrides::default())
    }

    /// [`Self::size_of`] with the flags a parent sets in place of the
    /// ones `src` holds, the size of `write_printed_in`.
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of_in<S: QueryExtEntryForm + ?Sized>(src: &S, over: &QueryExtEntryOverrides) -> usize {
        let mut _n: usize = 0;
        let _d_header: u8 = src.body().tag();
        let mut _c_header: u8 = (src.header() & !0x7F) | _d_header;
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += match src.body() {
            QueryExtEntryVariantForm::CodecZenohQueryValueZbuf(_b) => super::query_value_zbuf::QueryValueZbufWire::size_of(_b),
            QueryExtEntryVariantForm::Default(QueryExtEntryDefaultArm { body: _b, .. }) => super::query_ext_body::QueryExtBodyWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `QueryExtEntryPartsBody::CodecZenohQueryValueZbuf`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_query_value_zbuf<K: SceSink>(src: &QueryExtEntryEnvelopeParts, body: &super::query_value_zbuf::QueryValueZbufParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_query_value_zbuf(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_query_value_zbuf`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_query_value_zbuf<K: SceSink>(src: &QueryExtEntryEnvelopeParts, body: &super::query_value_zbuf::QueryValueZbufParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_query_value_zbuf_in(src, body, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_codec_zenoh_query_value_zbuf`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_codec_zenoh_query_value_zbuf_in<K: SceSink>(src: &QueryExtEntryEnvelopeParts, body: &super::query_value_zbuf::QueryValueZbufParts<'_>, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header: u8 = 67;
        let mut _c_header: u8 = (src.header() & !0x7F) | _d_header;
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        ::sce_forge_runtime::cold::put_u8(w, _c_header)?;
        super::query_value_zbuf::QueryValueZbufForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_query_value_zbuf`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_query_value_zbuf(src: &QueryExtEntryEnvelopeParts, body: &super::query_value_zbuf::QueryValueZbufParts<'_>) -> usize {
        let over = &QueryExtEntryOverrides::default();
        let mut _n: usize = 0;
        let _d_header: u8 = 67;
        let mut _c_header: u8 = (src.header() & !0x7F) | _d_header;
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += super::query_value_zbuf::QueryValueZbufWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the default arm, whose tag and body are the pair `default`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<K: SceSink>(src: &QueryExtEntryEnvelopeParts, default: QueryExtEntryDefaultArm<&super::query_ext_body::QueryExtBodyParts<'_>>, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, default, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<K: SceSink>(src: &QueryExtEntryEnvelopeParts, default: QueryExtEntryDefaultArm<&super::query_ext_body::QueryExtBodyParts<'_>>, w: &mut K) -> Result<(), K::Error> {
        Self::write_default_in(src, default, w, &QueryExtEntryOverrides::default())
    }

    /// [`Self::write_default`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_default_in<K: SceSink>(src: &QueryExtEntryEnvelopeParts, default: QueryExtEntryDefaultArm<&super::query_ext_body::QueryExtBodyParts<'_>>, w: &mut K, over: &QueryExtEntryOverrides) -> Result<(), K::Error> {
        let (tag, body) = (default.tag(), *default.body());
        let _d_header: u8 = tag.get();
        let mut _c_header: u8 = (src.header() & !0x7F) | _d_header;
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        ::sce_forge_runtime::cold::put_u8(w, _c_header)?;
        super::query_ext_body::QueryExtBodyForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_default(src: &QueryExtEntryEnvelopeParts, default: QueryExtEntryDefaultArm<&super::query_ext_body::QueryExtBodyParts<'_>>) -> usize {
        let (tag, body) = (default.tag(), *default.body());
        let over = &QueryExtEntryOverrides::default();
        let mut _n: usize = 0;
        let _d_header: u8 = tag.get();
        let mut _c_header: u8 = (src.header() & !0x7F) | _d_header;
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += super::query_ext_body::QueryExtBodyWire::size_of(body);
        _n
    }
}

impl<S: QueryExtEntryForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for QueryExtEntryWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as QueryExtEntryForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl QueryExtEntryWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: QueryExtEntryForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: QueryExtEntryForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as QueryExtEntryForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `QueryExtEntryView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait QueryExtEntryHook<'f>: super::query_value_zbuf::QueryValueZbufHook<'f> + super::query_ext_body::QueryExtBodyHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::query_value_zbuf::QueryValueZbufHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::query_ext_body::QueryExtBodyHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        None
    }

    /// Show `entry`, an entry of the chain `site` the view's table read, to the
    /// `ChainHook` of its type; `None` for an entry of a type no chain the read
    /// reaches holds.
    #[doc(hidden)]
    fn show_table_entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Option<Result<(), ::sce_forge_runtime::codec::EntryRefused>> {
        if let Some(shown) = <Self as super::query_value_zbuf::QueryValueZbufHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::query_ext_body::QueryExtBodyHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        None
    }

    /// The set of rules the `ChainHook` of the type of `entry` judges the entries
    /// of the chain `site` by (docs/adr/0199, D1); `None` for an entry of a type no
    /// chain the read reaches holds.
    #[doc(hidden)]
    fn table_admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> Option<&'static ::sce_forge_runtime::codec::AdmissionSet> {
        if let Some(set) = <Self as super::query_value_zbuf::QueryValueZbufHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::query_ext_body::QueryExtBodyHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        None
    }

    /// Hand `refused`, the entry of the chain `site` its admission refused, to the
    /// `ChainHook` of the type of `entry` (docs/adr/0199, D5); false for an entry of
    /// a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) -> bool {
        <Self as super::query_value_zbuf::QueryValueZbufHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::query_ext_body::QueryExtBodyHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> QueryExtEntryHook<'f> for H where H: super::query_value_zbuf::QueryValueZbufHook<'f> + super::query_ext_body::QueryExtBodyHook<'f> {}

/// A `QueryExtEntryHook` as the hook the table of `QueryExtEntryView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct QueryExtEntryTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + QueryExtEntryHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for QueryExtEntryTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as QueryExtEntryHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as QueryExtEntryHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as QueryExtEntryHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as QueryExtEntryHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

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

/// The number each carrier of `QueryExtEntry` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for QueryExtEntryView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.header),
            _ => 0,
        }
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
    CodecZenohQueryValueZbuf(QueryValueZbufView<'a>),
    Default(QueryExtEntryDefaultArm<QueryExtBodyView<'a>>),
}

impl<'a> Default for QueryExtEntryViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohQueryValueZbuf(QueryValueZbufView::default())
    }
}

#[allow(dead_code)]
#[repr(C)]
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

    /// [`Self::decode`] into a destination the caller owns, read where it
    /// stands ([`Self::read_into`]): no view is built elsewhere and copied in
    /// (docs/adr/0227). On `Err`, `_out` holds what the reads made of the
    /// frame and is not to be read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self, after_shm: u8) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, after_shm))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view: the
    /// view's default read into by [`Self::read_into`], the one body of a view
    /// that holds a body, an arm of its variant or an embedded body, read where
    /// it stands (docs/adr/0227, amendment of 2026-12-13). Every read is total,
    /// each refusal is recorded in the reader and the first of them is the
    /// frame's verdict.
    pub fn read(cursor: &mut SceReader<'a>, after_shm: u8) -> Self {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, after_shm);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195).
    #[inline(always)]
    pub fn read_with<H: QueryExtEntryHook<'a>>(cursor: &mut SceReader<'a>, after_shm: u8, _hook: &mut H) -> Self {
        Self::read(cursor, after_shm)
    }

    /// [`Self::read`] into `_out`, the place the caller names
    /// (docs/adr/0227): each field is written there once and each body the
    /// view holds, an arm of its variant or an embedded body, is read where it
    /// stands in `_out`, in place where `_out` holds that arm or a present
    /// body already, as a destination read into frame after frame does. An arm
    /// `_out` does not hold, or a gated body it holds none of, is first made
    /// holding its body's default, so each body is read by one call, and this
    /// is the one body of the view (docs/adr/0227, amendment of 2026-12-13).
    /// On a refusal `_out` holds what the reads made of the frame and is not
    /// to be read.
    ///
    /// No read of this view reaches a chain, so no hook is shown an entry: the
    /// body is read here, one function whatever hook
    /// [`Self::read_into_with`] is handed (docs/adr/0195).
    #[inline(never)]
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self, after_shm: u8) {
        let _hook = &mut ();
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = after_shm;
        // Decode fixed prefix (RFC §synth-5-B variant primitive: fields
        // sit before the variant suffix on the wire).
        let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
        let header = raw[0];
        // Dispatch on the tag field; each arm reads its body's view where
        // `_out.body` holds it (docs/adr/0227), by one call: where it holds
        // another arm, the arm is first made holding its body's default, as
        // the eager form installs it, so the body is read in place by its read
        // into place alone and no value read of it is reached from here
        // (docs/adr/0227, amendment of 2026-12-13). A destination read into
        // frame after frame holds the arm already and is read as it is. The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        match header & 0x7F {
            67u8 => {
                if !matches!(_out.body, QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(_)) {
                    _out.body = QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(QueryValueZbufView::default());
                }
                if let QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(_b) = &mut _out.body {
                    QueryValueZbufView::read_into_with(cursor, _b, after_shm, _hook);
                }
            }
            other => {
                if let QueryExtEntryViewVariant::Default(QueryExtEntryDefaultArm { tag: _t, .. }) = &mut _out.body {
                    *_t = QueryExtEntryUnknownTag(other);
                } else {
                    _out.body = QueryExtEntryViewVariant::Default(QueryExtEntryDefaultArm {
                        tag: QueryExtEntryUnknownTag(other),
                        body: QueryExtBodyView::default(),
                    });
                }
                if let QueryExtEntryViewVariant::Default(QueryExtEntryDefaultArm { body: _b, .. }) = &mut _out.body {
                    QueryExtBodyView::read_into_with(cursor, _b, (header >> 5) & 0x3, _hook);
                }
            }
        }
        _out.header = header;

    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook: no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195, docs/adr/0227).
    #[inline(always)]
    pub fn read_into_with<H: QueryExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, after_shm: u8, _hook: &mut H) {
        Self::read_into(cursor, _out, after_shm);
    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: QueryExtEntryHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, after_shm: u8, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, after_shm, hook))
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
            QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(_b) => {
                _out.body = QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            QueryExtEntryViewVariant::Default(QueryExtEntryDefaultArm { tag, body }) => {
                _out.body = QueryExtEntryVariantIn::Default(QueryExtEntryDefaultArm {
                    tag: *tag,
                    body: Default::default(),
                });
                if let QueryExtEntryVariantIn::Default(QueryExtEntryDefaultArm { body: _o, .. }) = &mut _out.body {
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
        QueryExtEntryWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade over [`Self::encode`], which refuses no
        /// value (docs/adr/0065).
        pub fn encode_to_vec(&self) -> Vec<u8> {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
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
            Self::CodecZenohQueryValueZbuf(_b) => QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b.try_into_owned_in::<S>()?),
            Self::Default(QueryExtEntryDefaultArm { tag, body }) => QueryExtEntryOwnedVariant::Default(QueryExtEntryDefaultArm { tag, body: body.try_into_owned_in::<S>()? }),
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
            QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b) => {
                *_out = QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(Default::default());
                if let QueryExtEntryVariantIn::CodecZenohQueryValueZbuf(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            QueryExtEntryOwnedVariant::Default(QueryExtEntryDefaultArm { tag, body }) => {
                *_out = QueryExtEntryVariantIn::Default(QueryExtEntryDefaultArm { tag: *tag, body: Default::default() });
                if let QueryExtEntryVariantIn::Default(QueryExtEntryDefaultArm { body: _o, .. }) = _out {
                    body.as_borrowed_into(_o);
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
pub trait QueryExtEntryOrigin: QueryExtEntryStorage + ::sce_forge_runtime::codec::OriginStorage + super::query_value_zbuf::QueryValueZbufOrigin + super::query_ext_body::QueryExtBodyOrigin {}

impl<S: QueryExtEntryStorage + ::sce_forge_runtime::codec::OriginStorage + super::query_value_zbuf::QueryValueZbufOrigin + super::query_ext_body::QueryExtBodyOrigin> QueryExtEntryOrigin for S {}

#[allow(dead_code)]
impl<'a, D> QueryExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtEntryLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: QueryExtEntryOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<QueryExtEntryOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohQueryValueZbuf(_b) => QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default(QueryExtEntryDefaultArm { tag, body }) => QueryExtEntryOwnedVariant::Default(QueryExtEntryDefaultArm { tag, body: body.try_into_owned_in_origin::<S>(origin)? }),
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