// SCE-MAP: interest_body:62 :: _forge_body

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
/// Where the build reads the value by its table, the profile also states
/// itself (InterestBodyStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait InterestBodyFrom<'f>: InterestBodyStorage + super::wireexpr::WireexprFrom<'f> {
    /// Read a `InterestBodyIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> InterestBodyIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut InterestBodyIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: InterestBodyStorage + super::wireexpr::WireexprFrom<'f>> InterestBodyFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> InterestBodyIn<S> {
        InterestBodyIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut InterestBodyIn<S>) {
        InterestBodyIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `InterestBodyIn`, or of a codec it holds, asks of a
/// storage profile beside InterestBodyStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait InterestBodyStated: InterestBodyStorage + ::sce_forge_runtime::table::StatedProfile + super::wireexpr::WireexprStated {}

impl<S: InterestBodyStorage + ::sce_forge_runtime::table::StatedProfile + super::wireexpr::WireexprStated> InterestBodyStated for S {}

/// What an encode of `InterestBodyIn` asks of a storage profile beside
/// InterestBodyStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (InterestBodyStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait InterestBodyWrite: InterestBodyStorage + super::wireexpr::WireexprWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &InterestBodyIn<Self>, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: InterestBodyStorage + super::wireexpr::WireexprWrite> InterestBodyWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &InterestBodyIn<S>, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error> {
        InterestBodyWire::write_printed_in(value, w, over)
    }
}
// `InterestBodyIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `InterestBody<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `InterestBodyOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct InterestBodyIn<S: InterestBodyStorage> {
    pub header: u8,
    pub keyexpr: ::sce_forge_runtime::codec::Maybe<WireexprOwned<S>>,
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

// `InterestBody` is not a table of its value's layout (docs/adr/0180, D1):
// the field `keyexpr` holds `codec_zenoh_wireexpr`, a body its caller's tag dispatches, which the row of a body hands nothing, so every build reads and writes it by its printed body.

// `InterestBody` by the size model (docs/adr/0203): printed: no table states it, since the field `keyexpr` holds `codec_zenoh_wireexpr`, a body its caller's tag dispatches, which the row of a body hands nothing.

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
    /// more bytes have arrived (RFC §synth-5-B, docs/adr/0128).
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: InterestBodyFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out)?;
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
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: InterestBodyFrom<'f> {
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
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        if (header & 0x10u8) != 0 {
            WireexprOwned::<S>::read_into(cursor, _out.keyexpr.get_or_insert_with(WireexprOwned::<S>::default), (header >> 5) & 0x1, (header >> 6) & 0x1);
        } else {
            _out.keyexpr = Default::default();
        }
        _out.header = header;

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

    /// The largest frame of this codec: no value encodes to more bytes.
    /// What `encode_to_vec` reserves, and the size of a caller-owned
    /// `SliceSink` that holds every frame.
    pub const MAX_ENCODED_BYTES: usize = 65548;

    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: InterestBodyWrite {
        InterestBodyWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade. Pre-reserves
        /// `MAX_ENCODED_BYTES` so the worst-case write path performs at
        /// most one allocation, then delegates to `encode` over a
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: InterestBodyWrite {
            let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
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

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// The forms of `InterestBody` its printed body writes, each read through these
/// accessors and written by the form the build gives the codec. A length,
/// a count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`InterestBodySource`], by filling the
/// parts ([`InterestBodyParts::of`]).
#[doc(hidden)]
pub trait InterestBodyForm: ::sce_forge_runtime::__private::Form {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `keyexpr` field.
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprForm>;

    /// [`Self::write_form`] with the flags a parent sets in place of the
    /// ones the value holds.
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        self.write_form_in(w, &InterestBodyOverrides::default())
    }
}

impl<T: InterestBodyForm + ?Sized> InterestBodyForm for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprForm> {
        (**self).keyexpr()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error> {
        (**self).write_form_in(w, over)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `InterestBody` says: its presented fields, each in the type
/// its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`InterestBodyParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait InterestBodySource {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `keyexpr` field.
    fn keyexpr(&self) -> Option<super::wireexpr::WireexprParts<'_>>;
}

/// A value of `InterestBody` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct InterestBodyParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `keyexpr` field.
    pub keyexpr: ::sce_forge_runtime::codec::Maybe<super::wireexpr::WireexprParts<'a>>,
}

impl<'a> ::sce_forge_runtime::__private::Form for InterestBodyParts<'a> {}

impl<'a> InterestBodyForm for InterestBodyParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprForm> {
        self.keyexpr.as_option()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error> {
        InterestBodyWire::write_printed_in(self, w, over)
    }
}

#[allow(dead_code)]
impl<'a> InterestBodyParts<'a> {
    /// The parts of what `src` says, each accessor of [`InterestBodySource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: InterestBodySource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            keyexpr: src.keyexpr().into(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        InterestBodyWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl<'a> InterestBodyParts<'a> {
    /// The least value of `InterestBody`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        header: 0,
        keyexpr: ::sce_forge_runtime::codec::Maybe::none(),
    };
}

impl<S: InterestBodyWrite> ::sce_forge_runtime::__private::Form for InterestBodyOwned<S> {}

impl<S: InterestBodyWrite> InterestBodyForm for InterestBodyOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprForm> {
        self.keyexpr.as_option()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error> {
        InterestBodyWire::write_printed_in(self, w, over)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for InterestBodyView<'a> {}

impl<'a> InterestBodyForm for InterestBodyView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> Option<&impl super::wireexpr::WireexprForm> {
        self.keyexpr.as_option()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error> {
        InterestBodyWire::write_printed_in(self, w, over)
    }
}

/// The codec `InterestBody` itself: what writes a form of its value (its value,
/// its view or its parts, [`InterestBodyParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InterestBodyWire;

#[allow(dead_code)]
impl InterestBodyWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `InterestBody::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: InterestBodyForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: InterestBodyForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed_in(src, w, &InterestBodyOverrides::default())
    }

    /// [`Self::write_printed`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_printed_in<S: InterestBodyForm + ?Sized, K: SceSink>(src: &S, w: &mut K, over: &InterestBodyOverrides) -> Result<(), K::Error> {
        let _p_header_r_0: bool = src.keyexpr().is_some();
        let _n_d_header_n_0: usize = src.keyexpr().map_or(0, |_b| usize::from(super::wireexpr::WireexprWire::input_n(_b)));
        let _f_d_header_n: Option<usize> = if src.keyexpr().is_some() { Some(_n_d_header_n_0) } else { None };
        let _d_header_m: Option<u8> = src.keyexpr().map(|_x| match super::wireexpr::WireexprForm::body(_x) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 });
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
        ::sce_forge_runtime::cold::put_u8(w, _c_header)?;
        if let Some(_v) = src.keyexpr() {
            super::wireexpr::WireexprForm::write_form(_v, w)?;
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[inline]
    pub fn size_of<S: InterestBodyForm + ?Sized>(src: &S) -> usize {
        Self::size_of_in(src, &InterestBodyOverrides::default())
    }

    /// [`Self::size_of`] with the flags a parent sets in place of the
    /// ones `src` holds, the size of `write_printed_in`.
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of_in<S: InterestBodyForm + ?Sized>(src: &S, over: &InterestBodyOverrides) -> usize {
        let mut _n: usize = 0;
        let _p_header_r_0: bool = src.keyexpr().is_some();
        let _n_d_header_n_0: usize = src.keyexpr().map_or(0, |_b| usize::from(super::wireexpr::WireexprWire::input_n(_b)));
        let _f_d_header_n: Option<usize> = if src.keyexpr().is_some() { Some(_n_d_header_n_0) } else { None };
        let _d_header_m: Option<u8> = src.keyexpr().map(|_x| match super::wireexpr::WireexprForm::body(_x) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 });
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
        _n += 1;
        if let Some(_v) = src.keyexpr() {
            _n += super::wireexpr::WireexprWire::size_of(_v);
        }
        _n
    }
}

impl<S: InterestBodyForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for InterestBodyWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as InterestBodyForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl InterestBodyWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: InterestBodyForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: InterestBodyForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as InterestBodyForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `InterestBodyView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait InterestBodyHook<'f>: super::wireexpr::WireexprHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::wireexpr::WireexprHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::wireexpr::WireexprHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::wireexpr::WireexprHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::wireexpr::WireexprHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> InterestBodyHook<'f> for H where H: super::wireexpr::WireexprHook<'f> {}

/// A `InterestBodyHook` as the hook the table of `InterestBodyView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct InterestBodyTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + InterestBodyHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for InterestBodyTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as InterestBodyHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as InterestBodyHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as InterestBodyHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as InterestBodyHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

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

/// The number each carrier of `InterestBody` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for InterestBodyView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.header),
            _ => 0,
        }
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
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct InterestBodyView<'a> {
    pub header: u8,
    pub keyexpr: ::sce_forge_runtime::codec::Maybe<WireexprView<'a>>,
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

    /// [`Self::decode`] into a destination the caller owns, read where it
    /// stands ([`Self::read_into`]): no view is built elsewhere and copied in
    /// (docs/adr/0227). On `Err`, `_out` holds what the reads made of the
    /// frame and is not to be read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view: the
    /// view's default read into by [`Self::read_into`], the one body of a view
    /// that holds a body, an arm of its variant or an embedded body, read where
    /// it stands (docs/adr/0227, amendment of 2026-12-13). Every read is total,
    /// each refusal is recorded in the reader and the first of them is the
    /// frame's verdict.
    pub fn read(cursor: &mut SceReader<'a>) -> Self {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195).
    #[inline(always)]
    pub fn read_with<H: InterestBodyHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        Self::read(cursor)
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
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self) {
        let _hook = &mut ();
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
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        if (header & 0x10u8) != 0 {
            WireexprView::read_into_with(cursor, _out.keyexpr.get_or_insert_with(WireexprView::default), (header >> 5) & 0x1, (header >> 6) & 0x1, _hook);
        } else {
            _out.keyexpr = Default::default();
        }
        _out.header = header;

    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook: no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195, docs/adr/0227).
    #[inline(always)]
    pub fn read_into_with<H: InterestBodyHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
        Self::read_into(cursor, _out);
    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: InterestBodyHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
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
        match self.keyexpr.as_option() {
            Some(_b) => _b.into_builder(_out.keyexpr.insert(Default::default()))?,
            None => _out.keyexpr = Default::default(),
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
        InterestBodyWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade over [`Self::encode`], which refuses no
        /// value (docs/adr/0065).
        pub fn encode_to_vec(&self) -> Vec<u8> {
            let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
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
            keyexpr: self.keyexpr.into_option().map(|_v| _v.try_into_owned_in::<S>()).transpose()?.into(),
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
        match self.keyexpr.as_option() {
            Some(_v) => _v.as_borrowed_into(_out.keyexpr.insert(Default::default())),
            None => _out.keyexpr = Default::default(),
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
            keyexpr: self.keyexpr.into_option().map(|_v| _v.try_into_owned_in_origin::<S>(origin)).transpose()?.into(),
        })
    }
}