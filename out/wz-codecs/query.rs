// SCE-MAP: query:124 :: _forge_body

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

use sce_forge_runtime::codec::{Bounded, ListView};
use super::query_ext_entry::QueryExtEntryView;

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::query_ext_entry::QueryExtEntryOwned;
/// The field `parameters` of `Query`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct QueryParametersField;

// `Inline` does not answer for `parameters`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// The field `extensions` of `Query`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct QueryExtensionsField;

// `Inline` does not answer for `extensions`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// What `QueryIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait QueryStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<QueryParametersField> + ::sce_forge_runtime::codec::HoldsList<QueryExtensionsField> + super::query_ext_entry::QueryExtEntryStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<QueryParametersField> + ::sce_forge_runtime::codec::HoldsList<QueryExtensionsField> + super::query_ext_entry::QueryExtEntryStorage> QueryStorage for S {}

/// What `QueryIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `Query` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait QueryLentStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<QueryExtensionsField> + super::query_ext_entry::QueryExtEntryLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<QueryExtensionsField> + super::query_ext_entry::QueryExtEntryLentStorage> QueryLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside QueryStorage: how it stores each field of that frame.
#[allow(dead_code)]
pub trait QueryFrom<'f>: QueryStorage + ::sce_forge_runtime::codec::StoresBytes<'f, QueryParametersField> + super::query_ext_entry::QueryExtEntryFrom<'f> {}

impl<'f, S: QueryStorage + ::sce_forge_runtime::codec::StoresBytes<'f, QueryParametersField> + super::query_ext_entry::QueryExtEntryFrom<'f>> QueryFrom<'f> for S {}

// `QueryIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `Query<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `QueryOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct QueryIn<S: QueryStorage> {
    pub header: u8,
    pub consolidation: Option<u64>,
    pub parameters_len: Option<u64>,
    pub parameters: Option<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsBytes<QueryParametersField>>::Bytes, { usize::MAX }>>,
    pub extensions: Option<QueryExtensionsList<S>>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `QueryIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type QueryOwned<S> = QueryIn<S>;

impl<S: QueryStorage> Default for QueryIn<S> {
    fn default() -> Self {
        Self {
            header: 0x03u8,
            consolidation: Default::default(),
            parameters_len: Default::default(),
            parameters: Default::default(),
            extensions: Default::default(),
        }
    }
}

/// How the chain `extensions` is read (docs/adr/0136): where it ends, and
/// how each entry is read, what it carries to the next and the kinds the
/// gates ask of it, each a part of this type, so the runtime's read of the
/// chain calls each by name.
#[allow(dead_code)]
pub struct QueryExtensionsChain;

impl ::sce_forge_runtime::codec::ChainEnds for QueryExtensionsChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = ::sce_forge_runtime::codec::ChainEnd::Flag;
    const DEPTH: Option<u32> = None;
}

impl<'f, S: QueryFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, QueryExtEntryOwned<S>, 1> for QueryExtensionsChain {
    type Kinds = ::sce_forge_runtime::codec::NoKinds;

    #[inline]
    fn read(_r: &mut SceReader<'f>, _a: &[u8; 1]) -> QueryExtEntryOwned<S> {
        QueryExtEntryOwned::<S>::read(_r, _a[0])
    }

    fn follows(_e: &QueryExtEntryOwned<S>) -> bool {
        _e.z()
    }

    fn carry(_e: &QueryExtEntryOwned<S>, _a: &mut [u8; 1]) {
        _a[0] = u8::from((u64::from(_e.header) & 127u64) == 4u64);
    }
}

/// The fields of `Query` in wire order, read by the runtime's one
/// walker: the codec is read once per event, not on the per-message path
/// (docs/adr/0155).
static QUERY_FIELDS: ::sce_forge_runtime::codec::FieldTable = {
    use ::sce_forge_runtime::codec::{Bits, Derive, Derived, FieldTable, Gate, Read, Row, Source};
    const ROWS: &[Row] = &[
        Row { read: Read::Uint { bytes: 1, big: true }, gate: Gate::Always },
        Row { read: Read::Zint { bits: 64 }, gate: Gate::Set(Bits::range(Source::Row(0), 5, 1)) },
        Row { read: Read::Zint { bits: 64 }, gate: Gate::Set(Bits::range(Source::Row(0), 6, 1)) },
        Row { read: Read::Bytes { len: Bits::whole(Source::Row(2)), max: u64::MAX }, gate: Gate::Set(Bits::range(Source::Row(0), 6, 1)) },
        Row { read: Read::Body { inputs: &[Bits::whole(Source::Row(0))] }, gate: Gate::Always },
    ];
    const DERIVED: &[Derive] = &[
        Derive { into: Bits::range(Source::Row(0), 5, 1), from: Derived::Present(1) },
        Derive { into: Bits::range(Source::Row(0), 6, 1), from: Derived::Present(3) },
        Derive { into: Bits::range(Source::Row(0), 7, 1), from: Derived::Present(4) },
        Derive { into: Bits::whole(Source::Row(2)), from: Derived::Count(3) },
    ];
    FieldTable::with_derived(ROWS, DERIVED)
};

// The stores of `Query` by the index of each row of QUERY_FIELDS.
impl<'f, S: QueryFrom<'f>> ::sce_forge_runtime::codec::TableOut<'f> for QueryIn<S> {
    fn number(&mut self, row: usize, value: u64) {
        match row {
            0 => {
                self.header = value as u8;
            }
            1 => {
                self.consolidation = Some(value);
            }
            2 => {
                self.parameters_len = Some(value);
            }
            _ => {},
        }
    }
    fn bytes(&mut self, row: usize, bytes: &'f [u8]) -> Result<(), CodecError> {
        match row {
            3 => {
                let stored = match ::sce_forge_runtime::codec::Bounded::new(bytes) {
                    Some(value) => value.store::<S, QueryParametersField>(),
                    None => Err(CodecError::LengthOutOfRange),
                };
                match stored {
                    Ok(stored) => {
                        self.parameters = Some(stored);
                        Ok(())
                    }
                    Err(refused) => {
                        self.parameters = None;
                        Err(refused)
                    }
                }
            }
            _ => Ok(()),
        }
    }
    fn read(&mut self, row: usize, cursor: &mut SceReader<'f>, inputs: &[u64]) -> u64 {
        let _ = inputs;
        let _out = self;
        match row {
            4 => {
                let header: u8 = inputs.first().copied().unwrap_or(0) as u8;
                let _ = header;
                if (header & 0x80u8) != 0 {
            cursor.hold_with(|cursor| _out.extensions.get_or_insert_with(Default::default).refill_from((), |_vec| {
                ::sce_forge_runtime::codec::read_chain_into::<QueryExtensionsChain, _, 1>(cursor, _vec, [0], &mut [])
            }));
        } else {
            _out.extensions = None;
        }
                0
            }
            _ => 0,
        }
    }
    fn absent(&mut self, row: usize) {
        match row {
            1 => {
                self.consolidation = None;
            }
            2 => {
                self.parameters_len = None;
            }
            3 => {
                self.parameters = None;
            }
            _ => {},
        }
    }
}

/// A value of `Query` as the rows of `QUERY_FIELDS` say it, read through
/// [`QuerySource`] by the runtime's one writer (docs/adr/0155).
struct QueryRows<'s, S: ?Sized>(&'s S);

impl<S: QuerySource + ?Sized, E: ::core::fmt::Debug> ::sce_forge_runtime::codec::TableSource<E> for QueryRows<'_, S> {
    fn number(&self, row: usize) -> u64 {
        match row {
            0 => {
                u64::from(self.0.header())
            }
            1 => {
                self.0.consolidation().map_or(0, u64::from)
            }
            _ => 0,
        }
    }

    fn present(&self, row: usize) -> bool {
        match row {
            1 => {
                self.0.consolidation().is_some()
            }
            3 => {
                self.0.parameters().is_some()
            }
            4 => {
                self.0.extensions().is_some()
            }
            _ => true,
        }
    }

    fn byte_count(&self, row: usize) -> usize {
        match row {
            3 => {
                self.0.parameters().map_or(0, |_v| _v.len())
            }
            _ => 0,
        }
    }

    fn write_bytes(&self, row: usize, sink: &mut dyn ::sce_forge_runtime::codec::SceSink<Error = E>) -> Result<(), E> {
        match row {
            3 => {
                match self.0.parameters() {
                    Some(_v) => _v.write_to(sink),
                    None => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    fn write(&self, row: usize, sink: &mut dyn ::sce_forge_runtime::codec::SceSink<Error = E>, inputs: &[u64]) -> Result<(), E> {
        let _ = inputs;
        let src = self.0;
        let w = &mut ::sce_forge_runtime::codec::DynSink(sink);
        if row == 4 {
                let _h_header: u8 = inputs.first().copied().unwrap_or(0) as u8;
                let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
                if let Some(_v) = src.extensions() {
                    for (_i, _e) in _v.into_iter().enumerate() {
                        super::query_ext_entry::QueryExtEntryWire::write_source_in(&_e, w, &super::query_ext_entry::QueryExtEntryOverrides::header_z(_i + 1 < _k_extensions))?;
                    }
                }
        }
        Ok(())
    }
}

#[allow(dead_code)]
impl<S: QueryStorage> QueryIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: QueryFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out)?;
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: QueryFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    /// The body is the table of its fields, read by the runtime's one walker
    /// (docs/adr/0155): one call, placed by its sites as every body read is.
    #[inline(never)]
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: QueryFrom<'f> {
        ::sce_forge_runtime::codec::read_table(cursor, &QUERY_FIELDS, &[], _out);
    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: QueryFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    // RFC §synth-5-B flags primitive: per-bit-range accessors over
    // the carrier field. Single-bit (width=1) reads as bool; multi-bit
    // (width>=2) reads as the smallest unsigned integer that fits the
    // range. Setters mask + shift on the way in so out-of-range
    // callers can't corrupt sibling bits. Wire layout is unchanged —
    // the carrier still occupies its declared bytes.
    pub fn mid(&self) -> u8 {
        self.header & 0x1F
    }

    pub fn set_mid(&mut self, v: u8) {
        self.header = (self.header & !0x1F) | (v & 0x1F);
    }

    pub fn c(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn set_c(&mut self, v: bool) {
        if v {
            self.header |= 0x20;
        } else {
            self.header &= !0x20;
        }
    }

    pub fn p(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn set_p(&mut self, v: bool) {
        if v {
            self.header |= 0x40;
        } else {
            self.header &= !0x40;
        }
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
        QueryWire::encode_source(self, w)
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

/// The law the entries of `extensions` follow in the inputs they say, which
/// the list holds them to (docs/adr/0065 §6 R8).
#[allow(dead_code)]
pub type QueryExtensionsLaw = ::sce_forge_runtime::codec::AfterKey<QueryExtensionsAfterShm, QueryExtensionsHas0x4Key>;

/// The list `extensions` at the storage profile `S`, held to its law
/// (docs/adr/0065 §6 R8).
#[allow(dead_code)]
pub type QueryExtensionsList<S> = ::sce_forge_runtime::codec::Lawful<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<QueryExtensionsField>>::List<QueryExtEntryOwned<S>>, { usize::MAX }, 1>, QueryExtensionsLaw>;

/// The input `after_shm` each entry of `extensions` says, which the list hands
/// every entry as whether the entry before has the identifier 0x4 and holds to its law (docs/adr/0065 §6 R8).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryExtensionsAfterShm;

impl<E: super::query_ext_entry::QueryExtEntrySource + ?Sized> ::sce_forge_runtime::codec::Says<E> for QueryExtensionsAfterShm {
    fn says(entry: &E) -> Option<bool> {
        super::query_ext_entry::QueryExtEntryWire::input_after_shm(entry)
    }
}

/// The kind of entry the entry after which `extensions` supplies its input
/// set: an entry whose identifier is 0x4 (docs/adr/0065 §6 R8b).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryExtensionsHas0x4Key;

impl<E: super::query_ext_entry::QueryExtEntrySource + ?Sized> ::sce_forge_runtime::codec::Key<E> for QueryExtensionsHas0x4Key {
    fn matches(entry: &E) -> bool {
        (u64::from(super::query_ext_entry::QueryExtEntryEnvelopeSource::header(entry)) & 0x7F) == 4u64
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `Query` says: its presented fields. A length, a count
/// or the flag a gated field is announced by is not among them; the
/// encode computes those from what is ([`QueryWire::encode_source`]).
pub trait QuerySource {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `consolidation` field.
    fn consolidation(&self) -> Option<u64>;
    /// The `parameters` field.
    fn parameters(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, { usize::MAX }>>;
    /// The `extensions` field.
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Lawful<::sce_forge_runtime::codec::BoundedIter<impl Iterator<Item = impl super::query_ext_entry::QueryExtEntrySource> + Clone, { usize::MAX }, 1>, QueryExtensionsLaw>>;
}

impl<T: QuerySource + ?Sized> QuerySource for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
    fn consolidation(&self) -> Option<u64> {
        (**self).consolidation()
    }
    fn parameters(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, { usize::MAX }>> {
        (**self).parameters()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Lawful<::sce_forge_runtime::codec::BoundedIter<impl Iterator<Item = impl super::query_ext_entry::QueryExtEntrySource> + Clone, { usize::MAX }, 1>, QueryExtensionsLaw>> {
        (**self).extensions()
    }
}

/// A value of `Query` held in the types a caller already has: a source
/// ([`QuerySource`]) whose lists are slices within their bounds and whose
/// bodies are references.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct QueryParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `consolidation` field.
    pub consolidation: Option<u64>,
    /// The `parameters` field.
    pub parameters: Option<::sce_forge_runtime::codec::Bytes<'a, { usize::MAX }>>,
    /// The `extensions` field.
    pub extensions: Option<::sce_forge_runtime::codec::Lawful<::sce_forge_runtime::codec::Bounded<&'a [super::query_ext_entry::QueryExtEntryParts<'a>], { usize::MAX }, 1>, QueryExtensionsLaw>>,
}

impl<'a> QuerySource for QueryParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn consolidation(&self) -> Option<u64> {
        self.consolidation
    }
    fn parameters(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, { usize::MAX }>> {
        self.parameters
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Lawful<::sce_forge_runtime::codec::BoundedIter<impl Iterator<Item = impl super::query_ext_entry::QueryExtEntrySource> + Clone, { usize::MAX }, 1>, QueryExtensionsLaw>> {
        self.extensions.as_ref().map(|_l| _l.walk())
    }
}

impl<S: QueryStorage> QuerySource for QueryOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
    fn consolidation(&self) -> Option<u64> {
        self.consolidation
    }
    fn parameters(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, { usize::MAX }>> {
        self.parameters.as_ref().map(::sce_forge_runtime::codec::Bounded::as_bytes)
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Lawful<::sce_forge_runtime::codec::BoundedIter<impl Iterator<Item = impl super::query_ext_entry::QueryExtEntrySource> + Clone, { usize::MAX }, 1>, QueryExtensionsLaw>> {
        self.extensions.as_ref().map(|_l| _l.list_walk())
    }
}

impl<'a> QuerySource for QueryView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn consolidation(&self) -> Option<u64> {
        self.consolidation
    }
    fn parameters(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, { usize::MAX }>> {
        self.parameters
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Lawful<::sce_forge_runtime::codec::BoundedIter<impl Iterator<Item = impl super::query_ext_entry::QueryExtEntrySource> + Clone, { usize::MAX }, 1>, QueryExtensionsLaw>> {
        self.extensions.as_ref().map(|_l| _l.walk())
    }
}

/// The codec `Query` itself: what writes a value read through
/// [`QuerySource`], holding no value and naming no storage profile. Every
/// form of the value, a parent and a view write through it, so a profile
/// that cannot hold some field is never asked for here (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryWire;

#[allow(dead_code)]
impl QueryWire {
    /// Encode what `src` says into the caller-owned sink: the bytes
    /// `Query::encode` writes for the value it holds, read through
    /// [`QuerySource`]. A length, a count or a gate flag is computed from what
    /// `src` presents. Every value `src` can present has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_source<S: QuerySource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_source(src, w)
    }

    /// [`Self::encode_source`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_source<S: QuerySource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        ::sce_forge_runtime::codec::write_table(w, &QUERY_FIELDS, &[], &QueryRows(src))
    }

    /// The bytes [`Self::write_source`] writes for `src`, counted with
    /// nothing written.
    #[doc(hidden)]
    pub fn count_source<S: QuerySource + ?Sized>(src: &S) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_source(src, &mut _c);
        _c.len()
    }
}

impl<S: QuerySource + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for QueryWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        Self::write_source(src, w)
    }
}

#[allow(dead_code)]
impl QueryWire {
    /// The size of the frame [`Self::encode_source`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: QuerySource + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: QuerySource + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        Self::write_source(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `QueryView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them.
#[allow(dead_code)]
pub trait QueryHook<'f>: ::sce_forge_runtime::codec::ChainHook<'f, super::query_ext_entry::QueryExtEntryView<'f>> + super::query_ext_entry::QueryExtEntryHook<'f> {}

impl<'f, H: ?Sized> QueryHook<'f> for H where H: ::sce_forge_runtime::codec::ChainHook<'f, super::query_ext_entry::QueryExtEntryView<'f>> + super::query_ext_entry::QueryExtEntryHook<'f> {}

/// How a list of `Query` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct QueryWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for QueryWalk {
    type Entry<'b> = QueryView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        QueryView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: QueryHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for QueryWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        QueryView::read_with(_r, _h)
    }
}

// `QueryView` is what a decode of `Query` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `Query` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `Query::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
pub struct QueryExtensionsWalk;

impl ::sce_forge_runtime::codec::ListWalk<1> for QueryExtensionsWalk {
    type Entry<'b> = QueryExtEntryView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 1]) -> Self::Entry<'b> {
        QueryExtEntryView::read_with(_r, _a[0], &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 1]) { _s[0] = u8::from((u64::from(_e.header) & 127u64) == 4u64); }
}

impl<'f, H: super::query_ext_entry::QueryExtEntryHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 1> for QueryExtensionsWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 1], _h: &mut H) -> Self::Entry<'f> {
        QueryExtEntryView::read_with(_r, _a[0], _h)
    }
}

impl<'b> ::sce_forge_runtime::codec::ChainScanRule<super::query_ext_entry::QueryExtEntryView<'b>> for QueryExtensionsChain {
    const SITE: ::sce_forge_runtime::codec::ChainSite = ::sce_forge_runtime::codec::ChainSite { codec: "query", field: "extensions" };

    fn follows(_e: &super::query_ext_entry::QueryExtEntryView<'b>) -> bool {
        _e.z()
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct QueryView<'a> {
    pub header: u8,
    pub consolidation: Option<u64>,
    pub parameters_len: Option<u64>,
    pub parameters: Option<::sce_forge_runtime::codec::Bytes<'a, { usize::MAX }>>,
    pub extensions: Option<::sce_forge_runtime::codec::Lawful<Bounded<ListView<'a, QueryExtensionsWalk, 1>, { usize::MAX }, 1>, QueryExtensionsLaw>>,
}

impl<'a> Default for QueryView<'a> {
    fn default() -> Self {
        Self {
            header: 0x03u8,
            consolidation: Default::default(),
            parameters_len: Default::default(),
            parameters: Default::default(),
            extensions: Default::default(),
        }
    }
}

#[allow(dead_code)]
impl<'a> QueryView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`QueryIn::decode`], held as a view. On success the
    /// cursor advances past the consumed bytes; on a refusal it does not move.
    /// The view is the value its read builds, answered as it is: no default of
    /// it is made first and copied over (docs/adr/0137).
    pub fn decode(cursor: &mut SceCursor<'a>) -> Result<Self, CodecError> {
        cursor.read_frame(Self::read)
    }

    /// [`Self::decode`] into a destination the caller owns. On `Err`, `_out`
    /// holds what the reads made of the frame and is not to be read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| *_out = Self::read(cursor))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view built
    /// once from what its reads return (docs/adr/0128): a view is a value of a
    /// few words, so no field of it is written first with a default and then
    /// with what the frame says, and no arm's body is installed before it is
    /// read. Every read is total, each refusal is recorded in the reader and the
    /// first of them is the frame's verdict.
    pub fn read(cursor: &mut SceReader<'a>) -> Self {
        Self::read_with(cursor, &mut ())
    }

    /// [`Self::read`], each entry of every chain the frame holds, this view's
    /// and those of every body it reads, shown to `_hook` right after the entry
    /// is read (docs/adr/0130). What the hook refuses is the frame's refusal.
    /// The hook is generic, so a read with `()` is [`Self::read`] itself. A
    /// view that embeds, dispatches to or lists this one reads it through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    #[inline(never)]
    pub fn read_with<H: QueryHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        // Streaming decode (SSOT selection: `needs_streaming`).
        // The positional `raw[byte_off]` path is valid only when every
        // field's absolute offset is fixed at codegen time; this branch
        // handles every codec where it is not — present-if-gated fields
        // (runtime presence), VLE / repeat / TLV-chain / embed fields
        // (runtime width), string fields (UTF-8 decode), and a fixed field
        // after a variable-length payload (offset depends on the payload
        // length). Each field reads its own bytes from the reader and
        // consumes exactly what it read. Per-field `is_repeat` /
        // `is_tlv_chain` / `is_embed` route to their dedicated helpers;
        // every other field flows through `present_if_decode_stmt`, whose
        // non-gated arm covers plain fixed / tail / length-ref / VLE reads.
        let header = {
            let raw = cursor.take_array::<1>();
            raw[0]
        };
        let consolidation = if (header & 0x20u8) != 0 {
            let _v = cursor.read_vle_u64();
            Some(_v)
        } else {
            None
        };
        let parameters_len = if (header & 0x40u8) != 0 {
            let _v = cursor.read_vle_u64();
            Some(_v)
        } else {
            None
        };
        let parameters = if let Some(_len) = parameters_len {
            let _n = cursor.settle(usize::try_from(_len).map_err(|_| CodecError::NeedMoreBytes));
            Some(cursor.take_slice(_n))
        } else {
            None
        };
        let parameters = cursor.settle(parameters.map(|_v| ::sce_forge_runtime::codec::Bounded::new(_v).ok_or(CodecError::LengthOutOfRange)).transpose());
        #[allow(clippy::needless_late_init)]
        let extensions: Option<::sce_forge_runtime::codec::Lawful<Bounded<ListView<'a, QueryExtensionsWalk, 1>, { usize::MAX }, 1>, QueryExtensionsLaw>>;
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let _count = ::sce_forge_runtime::codec::walk_chain::<QueryExtensionsWalk, QueryExtensionsChain, _, 1>(cursor, _hook, ::sce_forge_runtime::codec::ChainScan { args: [0] });
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [0])).ok_or(CodecError::TooManyElements).and_then(|_l| ::sce_forge_runtime::codec::Lawful::new((), _l).ok_or(CodecError::PresentIfMismatch)).map(Some));
        } else {
            extensions = None;
        }
        Self {
            header,
            consolidation,
            parameters_len,
            parameters,
            extensions,
        }

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_with`]); the frame's verdict is the first refusal, the
    /// hook's among them.
    pub fn decode_with<H: QueryHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| *_out = Self::read_with(cursor, hook))
    }

    /// [`Self::read`] into a destination the caller owns.
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self) {
        *_out = Self::read(cursor);
    }

    /// Fill `_out`, the builder form [`QueryIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut QueryIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: QueryLentStorage {
        _out.header = self.header;
        _out.consolidation = self.consolidation;
        _out.parameters_len = self.parameters_len;
        _out.parameters = self.parameters;
        match &self.extensions {
            Some(_l) => _out.extensions.insert(Default::default()).refill_from(_l.start(), |_vec| {
                    for _e in _l.iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?,
            None => _out.extensions = None,
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`QueryIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        QueryWire::encode_source(self, w)
    }

    /// Heap-backed convenience facade over [`Self::encode`], which refuses no
    /// value (docs/adr/0065).
    #[cfg(feature = "alloc")]
    pub fn encode_to_vec(&self) -> Vec<u8> {
        let mut _sce_v: Vec<u8> = Vec::new();
        let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
        _sce_v
    }

    pub fn mid(&self) -> u8 {
        self.header & 0x1F
    }

    pub fn c(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn p(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

// ── Owned projection (storage-parameterised native form) ─────────────
// `Query<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `QueryOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `QueryOwned<Heap>` holds growable
// containers with the declared capacities advisory, `QueryOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `QueryOwned` alone is the build's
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
// `let v: QueryOwned = QueryOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `Query<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> QueryIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`QueryOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: QueryFrom<'a>>(self) -> Result<QueryOwned<S>, CodecError> {
        Ok(QueryOwned {
            header: self.header,
            consolidation: self.consolidation,
            parameters_len: self.parameters_len,
            parameters: self.parameters.map(|_v| _v.store::<S, QueryParametersField>()).transpose()?,
            extensions: self.extensions.map(|_v| ::sce_forge_runtime::codec::try_collect_lawful(_v, |_e| _e.try_into_owned_in::<S>())).transpose()?,
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: QueryStorage> QueryOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<QueryIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut QueryIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        _out.header = self.header;
        _out.consolidation = self.consolidation;
        _out.parameters_len = self.parameters_len;
        _out.parameters = self.parameters.as_ref().map(::sce_forge_runtime::codec::Bounded::as_bytes);
        match &self.extensions {
            Some(_l) => _out.extensions.insert(Default::default()).refill_from(_l.start(), |_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, _l.inner(), |_e| _e.try_as_borrowed()))?,
            None => _out.extensions = None,
        }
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
    pub fn transcode_in<D: for<'x> QueryFrom<'x>>(&self) -> Result<QueryOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `Query` asks of a storage profile
/// beside QueryStorage: that it is an origin profile, and
/// that each byte string and text of `Query` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait QueryOrigin: QueryStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<QueryParametersField> + super::query_ext_entry::QueryExtEntryOrigin {}

impl<S: QueryStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<QueryParametersField> + super::query_ext_entry::QueryExtEntryOrigin> QueryOrigin for S {}

#[allow(dead_code)]
impl<'a, D> QueryIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryLentStorage {
    /// Project this borrowed view into an owned [`QueryOwned`]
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
    pub fn try_into_owned_in_origin<S: QueryOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<QueryOwned<S>, CodecError> {
        Ok(QueryOwned {
            header: self.header,
            consolidation: self.consolidation,
            parameters_len: self.parameters_len,
            parameters: self.parameters.map(|_v| ::sce_forge_runtime::codec::Bounded::from_built(<S as ::sce_forge_runtime::codec::OriginBytes<QueryParametersField>>::bytes_from(origin, _v.into_inner()))).transpose()?,
            extensions: self.extensions.map(|_v| ::sce_forge_runtime::codec::try_collect_lawful(_v, |_e| _e.try_into_owned_in_origin::<S>(origin))).transpose()?,
        })
    }
}