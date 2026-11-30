// SCE-MAP: interest_body:62 :: _forge_body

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

use super::wireexpr::WireexprView;

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::wireexpr::WireexprOwned;
/// What `InterestBodyIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait InterestBodyStorage: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr::WireexprStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr::WireexprStorage> InterestBodyStorage for S {}

/// What `InterestBodyIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `InterestBody` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait InterestBodyLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr::WireexprLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr::WireexprLentStorage> InterestBodyLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside InterestBodyStorage: how it stores each field of that frame.
#[allow(dead_code)]
pub trait InterestBodyFrom<'f>: InterestBodyStorage + super::wireexpr::WireexprFrom<'f> {}

impl<'f, S: InterestBodyStorage + super::wireexpr::WireexprFrom<'f>> InterestBodyFrom<'f> for S {}

// `InterestBodyIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `InterestBody<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `InterestBodyOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct InterestBodyIn<S: InterestBodyStorage> {
    pub header: u8,
    pub keyexpr: Option<WireexprOwned<S>>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type InterestBody<'a> = InterestBodyIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type InterestBodyOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = InterestBodyIn<S>;

impl<S: InterestBodyStorage> Default for InterestBodyIn<S> {
    fn default() -> Self {
        Self {
            header: Default::default(),
            keyexpr: Default::default(),
        }
    }
}

/// The fields of `InterestBody` in wire order, read by the runtime's one
/// walker: the codec is read once per event, not on the per-message path
/// (docs/adr/0155).
static INTEREST_BODY_FIELDS: ::sce_forge_runtime::codec::FieldTable = {
    use ::sce_forge_runtime::codec::{Bits, FieldTable, Gate, Read, Row, Source};
    const ROWS: &[Row] = &[
        Row { read: Read::Uint { bytes: 1, big: true }, gate: Gate::Always },
        Row { read: Read::Body { inputs: &[Bits::whole(Source::Row(0))] }, gate: Gate::Always },
    ];
    FieldTable::new(ROWS)
};

// The stores of `InterestBody` by the index of each row of INTEREST_BODY_FIELDS.
impl<'f, S: InterestBodyFrom<'f>> ::sce_forge_runtime::codec::TableOut<'f> for InterestBodyIn<S> {
    fn number(&mut self, row: usize, value: u64) {
        if row == 0 {
                self.header = value as u8;
        }
    }
    fn read(&mut self, row: usize, cursor: &mut SceReader<'f>, inputs: &[u64]) -> u64 {
        let _ = inputs;
        let _out = self;
        match row {
            1 => {
                let header: u8 = inputs.first().copied().unwrap_or(0) as u8;
                let _ = header;
                if (header & 0x10u8) != 0 {
            WireexprOwned::<S>::read_into(cursor, _out.keyexpr.get_or_insert_with(WireexprOwned::<S>::default), (header >> 5) & 0x1, (header >> 6) & 0x1);
        } else {
            _out.keyexpr = None;
        }
                0
            }
            _ => 0,
        }
    }
}

#[allow(dead_code)]
impl<S: InterestBodyStorage> InterestBodyIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: InterestBodyFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: InterestBodyFrom<'f> {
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
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: InterestBodyFrom<'f> {
        ::sce_forge_runtime::codec::read_table(cursor, &INTEREST_BODY_FIELDS, &[], _out);
    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: InterestBodyFrom<'f> {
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
    pub fn ke(&self) -> bool {
        (self.header & 0x01) != 0
    }

    pub fn set_ke(&mut self, v: bool) {
        if v {
            self.header |= 0x01;
        } else {
            self.header &= !0x01;
        }
    }

    pub fn su(&self) -> bool {
        (self.header & 0x02) != 0
    }

    pub fn set_su(&mut self, v: bool) {
        if v {
            self.header |= 0x02;
        } else {
            self.header &= !0x02;
        }
    }

    pub fn qu(&self) -> bool {
        (self.header & 0x04) != 0
    }

    pub fn set_qu(&mut self, v: bool) {
        if v {
            self.header |= 0x04;
        } else {
            self.header &= !0x04;
        }
    }

    pub fn to(&self) -> bool {
        (self.header & 0x08) != 0
    }

    pub fn set_to(&mut self, v: bool) {
        if v {
            self.header |= 0x08;
        } else {
            self.header &= !0x08;
        }
    }

    pub fn r(&self) -> bool {
        (self.header & 0x10) != 0
    }

    pub fn set_r(&mut self, v: bool) {
        if v {
            self.header |= 0x10;
        } else {
            self.header &= !0x10;
        }
    }

    pub fn n(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn set_n(&mut self, v: bool) {
        if v {
            self.header |= 0x20;
        } else {
            self.header &= !0x20;
        }
    }

    pub fn m(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn set_m(&mut self, v: bool) {
        if v {
            self.header |= 0x40;
        } else {
            self.header &= !0x40;
        }
    }

    pub fn ag(&self) -> bool {
        (self.header & 0x80) != 0
    }

    pub fn set_ag(&mut self, v: bool) {
        if v {
            self.header |= 0x80;
        } else {
            self.header &= !0x80;
        }
    }

    /// Worst-case encoded byte count for this codec — the upper bound
    /// against which `VecSink::new` reserves capacity in the
    /// `encode_to_vec` facade, and the natural reserve hint for
    /// caller-owned `SliceSink` allocations.
    pub const MAX_ENCODED_BYTES: usize = 65548;

    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        InterestBodyWire::encode_source(self, w)
    }

    /// Heap-backed convenience facade. Pre-reserves
    /// `MAX_ENCODED_BYTES` so the worst-case write path performs at
    /// most one allocation, then delegates to `encode` over a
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
        let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
        let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
        _sce_v
    }
}

/// Flags of `InterestBody` a parent sets in place of the ones a value presents:
/// the end flag of a chain whose entries are `InterestBody`, which the chain
/// derives from where an entry stands.
#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct InterestBodyOverrides {
    /// The `KE` flag of `header`, when a parent sets it.
    pub header_ke: Option<bool>,
    /// The `SU` flag of `header`, when a parent sets it.
    pub header_su: Option<bool>,
    /// The `QU` flag of `header`, when a parent sets it.
    pub header_qu: Option<bool>,
    /// The `TO` flag of `header`, when a parent sets it.
    pub header_to: Option<bool>,
    /// The `AG` flag of `header`, when a parent sets it.
    pub header_ag: Option<bool>,
}

#[allow(dead_code)]
impl InterestBodyOverrides {
    /// Sets `KE` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_ke(value: bool) -> Self {
        Self { header_ke: Some(value), ..Self::default() }
    }

    /// Sets `SU` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_su(value: bool) -> Self {
        Self { header_su: Some(value), ..Self::default() }
    }

    /// Sets `QU` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_qu(value: bool) -> Self {
        Self { header_qu: Some(value), ..Self::default() }
    }

    /// Sets `TO` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_to(value: bool) -> Self {
        Self { header_to: Some(value), ..Self::default() }
    }

    /// Sets `AG` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_ag(value: bool) -> Self {
        Self { header_ag: Some(value), ..Self::default() }
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `InterestBody` says: its presented fields. A length, a count
/// or the flag a gated field is announced by is not among them; the
/// encode computes those from what is ([`InterestBodyWire::encode_source`]).
pub trait InterestBodySource {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `keyexpr` field.
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprSource>;
}

impl<T: InterestBodySource + ?Sized> InterestBodySource for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprSource> {
        (**self).keyexpr()
    }
}

/// A value of `InterestBody` held in the types a caller already has: a source
/// ([`InterestBodySource`]) whose lists are slices within their bounds and whose
/// bodies are references.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct InterestBodyParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `keyexpr` field.
    pub keyexpr: Option<&'a super::wireexpr::WireexprParts<'a>>,
}

impl<'a> InterestBodySource for InterestBodyParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprSource> {
        self.keyexpr
    }
}

impl<S: InterestBodyStorage> InterestBodySource for InterestBodyOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprSource> {
        self.keyexpr.as_ref()
    }
}

impl<'a> InterestBodySource for InterestBodyView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprSource> {
        self.keyexpr.as_ref()
    }
}

/// The codec `InterestBody` itself: what writes a value read through
/// [`InterestBodySource`], holding no value and naming no storage profile. Every
/// form of the value, a parent and a view write through it, so a profile
/// that cannot hold some field is never asked for here (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InterestBodyWire;

#[allow(dead_code)]
impl InterestBodyWire {
    /// Encode what `src` says into the caller-owned sink: the bytes
    /// `InterestBody::encode` writes for the value it holds, read through
    /// [`InterestBodySource`]. A length, a count or a gate flag is computed from what
    /// `src` presents. Every value `src` can present has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_source<S: InterestBodySource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_source(src, w)
    }

    /// [`Self::encode_source`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_source<S: InterestBodySource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_source_in(src, w, &InterestBodyOverrides::default())
    }

    /// [`Self::write_source`] with the flags a parent sets in place of the
    /// ones `src` presents.
    #[doc(hidden)]
    pub fn write_source_in<S: InterestBodySource + ?Sized, K: SceSink>(src: &S, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error> {
        let _p_header_r_0: bool = src.keyexpr().is_some();
        let _n_d_header_n_0: usize = src.keyexpr().map_or(0, |_b| usize::from(super::wireexpr::WireexprWire::input_n(_b)));
        let _f_d_header_n: Option<usize> = if src.keyexpr().is_some() { Some(_n_d_header_n_0) } else { None };
        let _d_header_m: Option<u8> = src.keyexpr().map(|_x| match super::wireexpr::WireexprSource::body(_x) { super::wireexpr::WireexprVariantSource::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantSource::WireexprLocal(_) => 1 });
        let mut _c_header: u8 = (src.header() & !0x10) | (u8::from(_p_header_r_0) << 4);
        if let Some(_n) = _f_d_header_n {
            _c_header = (_c_header & !0x20) | ((_n as u8) << 5);
        }
        if let Some(_n) = _d_header_m {
            _c_header = (_c_header & !0x40) | (_n << 6);
        }
        if let Some(_o) = over.header_ke {
            _c_header = (_c_header & !0x1) | u8::from(_o);
        }
        if let Some(_o) = over.header_su {
            _c_header = (_c_header & !0x2) | (u8::from(_o) << 1);
        }
        if let Some(_o) = over.header_qu {
            _c_header = (_c_header & !0x4) | (u8::from(_o) << 2);
        }
        if let Some(_o) = over.header_to {
            _c_header = (_c_header & !0x8) | (u8::from(_o) << 3);
        }
        if let Some(_o) = over.header_ag {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        if let Some(_v) = src.keyexpr() {
            super::wireexpr::WireexprWire::write_source(_v, w)?;
        }
        Ok(())
    }

    /// The bytes [`Self::write_source`] writes for `src`, counted with
    /// nothing written.
    #[doc(hidden)]
    pub fn count_source<S: InterestBodySource + ?Sized>(src: &S) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_source(src, &mut _c);
        _c.len()
    }
}

impl<S: InterestBodySource + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for InterestBodyWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        Self::write_source(src, w)
    }
}

#[allow(dead_code)]
impl InterestBodyWire {
    /// The size of the frame [`Self::encode_source`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: InterestBodySource + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: InterestBodySource + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        Self::write_source(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `InterestBodyView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them.
#[allow(dead_code)]
pub trait InterestBodyHook<'f>: super::wireexpr::WireexprHook<'f> {}

impl<'f, H: ?Sized> InterestBodyHook<'f> for H where H: super::wireexpr::WireexprHook<'f> {}

/// How a list of `InterestBody` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct InterestBodyWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for InterestBodyWalk {
    type Entry<'b> = InterestBodyView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        InterestBodyView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: InterestBodyHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for InterestBodyWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        InterestBodyView::read_with(_r, _h)
    }
}

// `InterestBodyView` is what a decode of `InterestBody` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `InterestBody` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `InterestBody::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct InterestBodyView<'a> {
    pub header: u8,
    pub keyexpr: Option<WireexprView<'a>>,
}

#[allow(dead_code)]
impl<'a> InterestBodyView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`InterestBodyIn::decode`], held as a view. On success the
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
    pub fn read_with<H: InterestBodyHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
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
        #[allow(clippy::needless_late_init)]
        let keyexpr: Option<WireexprView<'a>>;
        if (header & 0x10u8) != 0 {
            keyexpr = Some(WireexprView::read_with(cursor, (header >> 5) & 0x1, (header >> 6) & 0x1, _hook));
        } else {
            keyexpr = None;
        }
        Self {
            header,
            keyexpr,
        }

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_with`]); the frame's verdict is the first refusal, the
    /// hook's among them.
    pub fn decode_with<H: InterestBodyHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| *_out = Self::read_with(cursor, hook))
    }

    /// [`Self::read`] into a destination the caller owns.
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self) {
        *_out = Self::read(cursor);
    }

    /// Fill `_out`, the builder form [`InterestBodyIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut InterestBodyIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: InterestBodyLentStorage {
        _out.header = self.header;
        match &self.keyexpr {
            Some(_b) => _b.into_builder(_out.keyexpr.insert(Default::default()))?,
            None => _out.keyexpr = None,
        }
        Ok(())
    }

    /// Worst-case encoded byte count for this codec, as
    /// [`InterestBodyIn::MAX_ENCODED_BYTES`].
    pub const MAX_ENCODED_BYTES: usize = 65548;

    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`InterestBodyIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        InterestBodyWire::encode_source(self, w)
    }

    /// Heap-backed convenience facade over [`Self::encode`], which refuses no
    /// value (docs/adr/0065).
    #[cfg(feature = "alloc")]
    pub fn encode_to_vec(&self) -> Vec<u8> {
        let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
        let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
        _sce_v
    }

    pub fn ke(&self) -> bool {
        (self.header & 0x01) != 0
    }

    pub fn su(&self) -> bool {
        (self.header & 0x02) != 0
    }

    pub fn qu(&self) -> bool {
        (self.header & 0x04) != 0
    }

    pub fn to(&self) -> bool {
        (self.header & 0x08) != 0
    }

    pub fn r(&self) -> bool {
        (self.header & 0x10) != 0
    }

    pub fn n(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn m(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn ag(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

// ── Owned projection (storage-parameterised native form) ─────────────
// `InterestBody<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `InterestBodyOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `InterestBodyOwned<Heap>` holds growable
// containers with the declared capacities advisory, `InterestBodyOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `InterestBodyOwned` alone is the build's
// default profile. Because the non-allocating profile is a *type*, this mirror
// carries no `alloc` gate at all — a list- or embed-bearing codec has an owned
// form on the heap-free tier too, and a heap-capable consumer can still pin a
// value to storage that is guaranteed not to allocate.
//
// `try_into_owned` is the fallible direction (one `?` per profile: on the
// growable profile the copy cannot fail, on the inline profile it enforces
// each declared bound); `as_borrowed` re-borrows any profile back
// into the single borrowed view that owns `encode`; `transcode_in` moves a
// value between profiles as a checked projection rather than a re-decode.
//
// Decoding picks the profile from the call (`try_into_owned_in::<Inline>()`).
// Hand-assembling one instead names it on the value or its binding —
// `let v: InterestBodyOwned = InterestBodyOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `InterestBody<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> InterestBodyIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: InterestBodyLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`InterestBodyOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: InterestBodyFrom<'a>>(self) -> Result<InterestBodyOwned<S>, CodecError> {
        Ok(InterestBodyOwned {
            header: self.header,
            keyexpr: self.keyexpr.map(|_v| _v.try_into_owned_in::<S>()).transpose()?,
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<InterestBodyOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: InterestBodyStorage> InterestBodyOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    pub fn as_borrowed(&self) -> InterestBodyIn<::sce_forge_runtime::codec::Lent<'_, S>> {
        let mut _out = Default::default();
        self.as_borrowed_into(&mut _out);
        _out
    }

    /// [`Self::as_borrowed`] into a destination the caller owns, each
    /// bounded list and embedded body projected in the field where it sits.
    ///
    /// A bounded list moves by copying its whole declared capacity, so a
    /// projection that returns one copies the declared maximum at every layer
    /// it passes through (the optional wrapper, the borrowed struct, the
    /// variant, the caller's binding), however few entries the list holds. A
    /// caller on a path where that shows projects into a destination it owns,
    /// then encodes from it. On `Err`, `_out` holds what was projected so far
    /// and is not to be read.
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut InterestBodyIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        _out.header = self.header;
        match &self.keyexpr {
            Some(_v) => _v.as_borrowed_into(_out.keyexpr.insert(Default::default())),
            None => _out.keyexpr = None,
        }
        
    }

    /// Move this value to a different storage profile — growable to inline
    /// when handing it to a path that must not allocate, or inline to
    /// growable when it is leaving that path.
    ///
    /// A checked projection through the borrowed view, not a re-decode: the
    /// bytes are copied once and every destination capacity is enforced, so
    /// a value that cannot fit the target profile is rejected here rather
    /// than truncated.
    pub fn transcode_in<D: for<'x> InterestBodyFrom<'x>>(&self) -> Result<InterestBodyOwned<D>, CodecError> {
        self.as_borrowed().try_into_owned_in::<D>()
    }
}

/// What the origin projection of `InterestBody` asks of a storage profile
/// beside InterestBodyStorage: that it is an origin profile, and
/// that each byte string and text of `InterestBody` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait InterestBodyOrigin: InterestBodyStorage + ::sce_forge_runtime::codec::OriginStorage + super::wireexpr::WireexprOrigin {}

impl<S: InterestBodyStorage + ::sce_forge_runtime::codec::OriginStorage + super::wireexpr::WireexprOrigin> InterestBodyOrigin for S {}

#[allow(dead_code)]
impl<'a, D> InterestBodyIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: InterestBodyLentStorage {
    /// Project this borrowed view into an owned [`InterestBodyOwned`]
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
    pub fn try_into_owned_in_origin<S: InterestBodyOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<InterestBodyOwned<S>, CodecError> {
        Ok(InterestBodyOwned {
            header: self.header,
            keyexpr: self.keyexpr.map(|_v| _v.try_into_owned_in_origin::<S>(origin)).transpose()?,
        })
    }
}