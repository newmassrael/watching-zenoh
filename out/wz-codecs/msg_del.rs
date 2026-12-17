// SCE-MAP: msg_del:76 :: _forge_body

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

use sce_forge_runtime::codec::{Bounded, ListView};
use super::timestamp::TimestampView;

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::timestamp::TimestampOwned;
use super::ext_entry::ExtEntryOwned;
/// The field `extensions` of `MsgDel`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct MsgDelExtensionsField;

// `Inline` does not answer for `extensions`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// What `MsgDelIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait MsgDelStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgDelExtensionsField> + super::timestamp::TimestampStorage + super::ext_entry::ExtEntryStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgDelExtensionsField> + super::timestamp::TimestampStorage + super::ext_entry::ExtEntryStorage> MsgDelStorage for S {}

/// What `MsgDelIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `MsgDel` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait MsgDelLentStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgDelExtensionsField> + super::timestamp::TimestampLentStorage + super::ext_entry::ExtEntryLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgDelExtensionsField> + super::timestamp::TimestampLentStorage + super::ext_entry::ExtEntryLentStorage> MsgDelLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside MsgDelStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (MsgDelStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait MsgDelFrom<'f>: MsgDelStorage + super::timestamp::TimestampFrom<'f> + super::ext_entry::ExtEntryFrom<'f> {
    /// Read a `MsgDelIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> MsgDelIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut MsgDelIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: MsgDelStorage + super::timestamp::TimestampFrom<'f> + super::ext_entry::ExtEntryFrom<'f>> MsgDelFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> MsgDelIn<S> {
        MsgDelIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut MsgDelIn<S>) {
        MsgDelIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `MsgDelIn`, or of a codec it holds, asks of a
/// storage profile beside MsgDelStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait MsgDelStated: MsgDelStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<MsgDelExtensionsField> + super::timestamp::TimestampStated + super::ext_entry::ExtEntryStated {}

impl<S: MsgDelStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<MsgDelExtensionsField> + super::timestamp::TimestampStated + super::ext_entry::ExtEntryStated> MsgDelStated for S {}

/// What an encode of `MsgDelIn` asks of a storage profile beside
/// MsgDelStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (MsgDelStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait MsgDelWrite: MsgDelStorage + super::timestamp::TimestampWrite + super::ext_entry::ExtEntryWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &MsgDelIn<Self>, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: MsgDelStorage + super::timestamp::TimestampWrite + super::ext_entry::ExtEntryWrite> MsgDelWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &MsgDelIn<S>, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error> {
        MsgDelWire::write_printed_in(value, w, over)
    }
}
// `MsgDelIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `MsgDel<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `MsgDelOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct MsgDelIn<S: MsgDelStorage> {
    pub header: u8,
    pub timestamp: ::sce_forge_runtime::codec::Maybe<TimestampOwned<S>>,
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<MsgDelExtensionsField>>::List<ExtEntryOwned<S>>, { usize::MAX }, 1>>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `MsgDelIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type MsgDelOwned<S> = MsgDelIn<S>;

impl<S: MsgDelStorage> Default for MsgDelIn<S> {
    fn default() -> Self {
        Self {
            header: 0x02u8,
            timestamp: Default::default(),
            extensions: Default::default(),
        }
    }
}

#[allow(dead_code)]
impl<S: MsgDelStated> MsgDelIn<S> {
    /// How the table scans the chain `extensions` (docs/adr/0180, D4):
    /// where it ends, its depth and the bits of its entry's carrier that end it.
    const LAYOUT_EXTENSIONS_SCAN: &'static ::sce_forge_runtime::codec::ChainScanTable = &::sce_forge_runtime::codec::ChainScanTable::new(
        ::sce_forge_runtime::codec::ChainTable::new(
            ::sce_forge_runtime::codec::ChainEnd::Flag,
            None,
            ::sce_forge_runtime::codec::Span::range(7, 1),
            &[],
            0,
        ),
        0,
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, header), ::sce_forge_runtime::table::Form::Fixed { bytes: 1, order: ::sce_forge_runtime::table::Order::Big, signed: false, into: Some(<u8 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 5, width: 1, from: ::sce_forge_runtime::table::DerivedFrom::Present(1) }, ::sce_forge_runtime::table::Derivation { shift: 7, width: 1, from: ::sce_forge_runtime::table::DerivedFrom::Present(2) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, timestamp), ::sce_forge_runtime::table::Form::Nested { table: <super::timestamp::TimestampOwned<S> as ::sce_forge_runtime::table::TableType>::TABLE, length: None, inputs: &[] }).gated(::sce_forge_runtime::table::Gate::Set(::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 5, mask: 0x1 }), ::sce_forge_runtime::codec::Maybe::<TimestampOwned<S>>::VALUE_OFFSET),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, extensions), ::sce_forge_runtime::table::Form::Chain { scan: Self::LAYOUT_EXTENSIONS_SCAN, site: &MSG_DEL_EXTENSIONS_SITE, admit: None, kept: &[], entry: <super::ext_entry::ExtEntryOwned<S> as ::sce_forge_runtime::table::TableType>::TABLE, held: <S as ::sce_forge_runtime::table::StatesList<MsgDelExtensionsField>>::LIST }).gated(::sce_forge_runtime::table::Gate::Set(::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 7, mask: 0x1 }), ::sce_forge_runtime::codec::Maybe::<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<MsgDelExtensionsField>>::List<ExtEntryOwned<S>>, { usize::MAX }, 1>>::VALUE_OFFSET),
    ];
}

impl<S: MsgDelStated> ::sce_forge_runtime::__private::Sealed for MsgDelIn<S> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<S: MsgDelStated> ::sce_forge_runtime::table::TableType for MsgDelIn<S> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u8>(|v| &v.header);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<TimestampOwned<S>>>(|v| &v.timestamp);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<MsgDelExtensionsField>>::List<ExtEntryOwned<S>>, { usize::MAX }, 1>>>(|v| &v.extensions);
        let _: fn(&Self) = |v| {
            let Self { header: _, timestamp: _, extensions: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "msg_del",
                form: ::sce_forge_runtime::table::TableForm::Owned { profile: <S as ::sce_forge_runtime::table::StatedProfile>::NAME },
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}

// SAFETY: every place the table writes as lent is a byte string or a text of
// the profile `S`, here and in each codec the value holds, and `S` takes a
// frame of `'f` (`LendsFor<'f>`).
unsafe impl<'f, S: MsgDelStated + ::sce_forge_runtime::table::LendsFor<'f>> ::sce_forge_runtime::table::TableLayout<'f> for MsgDelIn<S> {}


/// How the chain `extensions` is read (docs/adr/0136): where it ends, and
/// how each entry is read, what it carries to the next and the kinds the
/// gates ask of it, each a part of this type, so the runtime's read of the
/// chain calls each by name.
#[allow(dead_code)]
pub struct MsgDelExtensionsChain;

impl ::sce_forge_runtime::codec::ChainEnds for MsgDelExtensionsChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = ::sce_forge_runtime::codec::ChainEnd::Flag;
    const DEPTH: Option<u32> = None;
}

impl<'f, S: MsgDelFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0> for MsgDelExtensionsChain {
    type Kinds = ::sce_forge_runtime::codec::NoKinds;

    #[inline]
    fn read(_r: &mut SceReader<'f>, _a: &[u8; 0]) -> ExtEntryOwned<S> {
        ExtEntryOwned::<S>::read(_r)
    }

    fn follows(_e: &ExtEntryOwned<S>) -> bool {
        _e.z()
    }
}

/// How the chain `extensions` is read by the form held in place of this
/// codec's body (docs/adr/0140): as [`MsgDelExtensionsChain`] reads it, each entry read
/// by its form held in place.
#[allow(dead_code)]
struct MsgDelExtensionsHeldChain;

impl ::sce_forge_runtime::codec::ChainEnds for MsgDelExtensionsHeldChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = <MsgDelExtensionsChain as ::sce_forge_runtime::codec::ChainEnds>::END;
    const DEPTH: Option<u32> = <MsgDelExtensionsChain as ::sce_forge_runtime::codec::ChainEnds>::DEPTH;
}

impl<'f, S: MsgDelFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0> for MsgDelExtensionsHeldChain {
    type Kinds = ::sce_forge_runtime::codec::NoKinds;

    #[inline]
    fn read(_r: &mut SceReader<'f>, _a: &[u8; 0]) -> ExtEntryOwned<S> {
        ExtEntryOwned::<S>::read_inline(_r)
    }

    fn follows(_e: &ExtEntryOwned<S>) -> bool {
        <MsgDelExtensionsChain as ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0>>::follows(_e)
    }
}

#[allow(dead_code)]
impl<S: MsgDelStorage> MsgDelIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: MsgDelFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: MsgDelFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    /// A body on the build's hot path reads the same body by
    /// [`Self::read_into_inline`], held in place (docs/adr/0140).
    #[inline(never)]
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: MsgDelFrom<'f> {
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
        if (header & 0x20u8) != 0 {
            TimestampOwned::<S>::read_into(cursor, _out.timestamp.get_or_insert_with(TimestampOwned::<S>::default));
        } else {
            _out.timestamp = Default::default();
        }
        if (header & 0x80u8) != 0 {
            cursor.hold_with(|cursor| _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                ::sce_forge_runtime::codec::read_chain_into::<MsgDelExtensionsChain, _, 0>(cursor, _vec, [], &mut [])
            }));
        } else {
            _out.extensions = Default::default();
        }
        _out.header = header;

    }

    /// [`Self::read_into`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_into_inline<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: MsgDelFrom<'f> {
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
        if (header & 0x20u8) != 0 {
            TimestampOwned::<S>::read_into_inline(cursor, _out.timestamp.get_or_insert_with(TimestampOwned::<S>::default));
        } else {
            _out.timestamp = Default::default();
        }
        if (header & 0x80u8) != 0 {
            cursor.hold_with(|cursor| _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                ::sce_forge_runtime::codec::read_chain_into::<MsgDelExtensionsHeldChain, _, 0>(cursor, _vec, [], &mut [])
            }));
        } else {
            _out.extensions = Default::default();
        }
        _out.header = header;

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: MsgDelFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read_into_inline`] of a value of its own: a list's entry, which the
    /// list then holds.
    #[inline(always)]
    pub fn read_inline<'f>(cursor: &mut SceReader<'f>) -> Self where S: MsgDelFrom<'f> {
        let mut _out = Self::default();
        Self::read_into_inline(cursor, &mut _out);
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

    pub fn t(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn set_t(&mut self, v: bool) {
        if v {
            self.header |= 0x20;
        } else {
            self.header &= !0x20;
        }
    }

    pub fn x(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn set_x(&mut self, v: bool) {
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
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: MsgDelWrite {
        MsgDelWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: MsgDelWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// Flags of `MsgDel` a parent sets in place of the ones a value presents:
/// the end flag of a chain whose entries are `MsgDel`, which the chain
/// derives from where an entry stands.
#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct MsgDelOverrides {
    /// The `X` flag of `header`, when a parent sets it.
    pub header_x: Option<bool>,
}

#[allow(dead_code)]
impl MsgDelOverrides {
    /// Sets `X` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_x(value: bool) -> Self {
        Self { header_x: Some(value), ..Self::default() }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// The forms of `MsgDel` its printed body writes, each read through these
/// accessors and written by the form the build gives the codec. A length,
/// a count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`MsgDelSource`], by filling the
/// parts ([`MsgDelParts::of`]).
#[doc(hidden)]
pub trait MsgDelForm: ::sce_forge_runtime::__private::Form {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `timestamp` field.
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm>;
    /// The `extensions` field.
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>>;

    /// [`Self::write_form`] with the flags a parent sets in place of the
    /// ones the value holds.
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        self.write_form_in(w, &MsgDelOverrides::default())
    }
}

impl<T: MsgDelForm + ?Sized> MsgDelForm for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        (**self).timestamp()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        (**self).extensions()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error> {
        (**self).write_form_in(w, over)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `MsgDel` says: its presented fields, each in the type
/// its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`MsgDelParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait MsgDelSource {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `timestamp` field.
    fn timestamp(&self) -> Option<super::timestamp::TimestampParts<'_>>;
    /// The `extensions` field.
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'_, super::ext_entry::ExtEntryParts<'_>>, { usize::MAX }, 1>>;
}

/// A value of `MsgDel` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct MsgDelParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `timestamp` field.
    pub timestamp: ::sce_forge_runtime::codec::Maybe<super::timestamp::TimestampParts<'a>>,
    /// The `extensions` field.
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1>>,
}

impl<'a> ::sce_forge_runtime::__private::Form for MsgDelParts<'a> {}

impl<'a> MsgDelForm for MsgDelParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        self.timestamp.as_option()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error> {
        MsgDelWire::write_printed_in(self, w, over)
    }
}

#[allow(dead_code)]
impl<'a> MsgDelParts<'a> {
    /// The parts of what `src` says, each accessor of [`MsgDelSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: MsgDelSource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            timestamp: src.timestamp().into(),
            extensions: src.extensions().into(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        MsgDelWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl<'a> MsgDelParts<'a> {
    /// The least value of `MsgDel`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        header: 0,
        timestamp: ::sce_forge_runtime::codec::Maybe::none(),
        extensions: ::sce_forge_runtime::codec::Maybe::none(),
    };
}

impl<S: MsgDelWrite> ::sce_forge_runtime::__private::Form for MsgDelOwned<S> {}

impl<S: MsgDelWrite> MsgDelForm for MsgDelOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        self.timestamp.as_option()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.list_iter())
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error> {
        MsgDelWire::write_printed_in(self, w, over)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for MsgDelView<'a> {}

impl<'a> MsgDelForm for MsgDelView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        self.timestamp.as_option()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error> {
        MsgDelWire::write_printed_in(self, w, over)
    }
}

/// The codec `MsgDel` itself: what writes a form of its value (its value,
/// its view or its parts, [`MsgDelParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MsgDelWire;

#[allow(dead_code)]
impl MsgDelWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `MsgDel::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: MsgDelForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: MsgDelForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed_in(src, w, &MsgDelOverrides::default())
    }

    /// [`Self::write_printed`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    #[inline(never)]
    pub fn write_printed_in<S: MsgDelForm + ?Sized, K: SceSink>(src: &S, w: &mut K, over: &MsgDelOverrides) -> Result<(), K::Error> {
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_t_0: bool = src.timestamp().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let mut _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_t_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        if let Some(_o) = over.header_x {
            _c_header = (_c_header & !0x40) | (u8::from(_o) << 6);
        }
        w.write_u8(_c_header)?;
        if let Some(_v) = src.timestamp() {
            super::timestamp::TimestampForm::write_form(_v, w)?;
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                super::ext_entry::ExtEntryForm::write_form_in(&_e, w, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions))?;
            }
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[inline]
    pub fn size_of<S: MsgDelForm + ?Sized>(src: &S) -> usize {
        Self::size_of_in(src, &MsgDelOverrides::default())
    }

    /// [`Self::size_of`] with the flags a parent sets in place of the
    /// ones `src` holds, the size of `write_printed_in`.
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of_in<S: MsgDelForm + ?Sized>(src: &S, over: &MsgDelOverrides) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_t_0: bool = src.timestamp().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let mut _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_t_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        if let Some(_o) = over.header_x {
            _c_header = (_c_header & !0x40) | (u8::from(_o) << 6);
        }
        _n += 1;
        if let Some(_v) = src.timestamp() {
            _n += super::timestamp::TimestampWire::size_of(_v);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n
    }
}

impl<S: MsgDelForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for MsgDelWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as MsgDelForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl MsgDelWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: MsgDelForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: MsgDelForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as MsgDelForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


#[allow(dead_code)]
impl<'a> MsgDelParts<'a> {
    /// How the table scans the chain `extensions` (docs/adr/0180, D4):
    /// where it ends, its depth and the bits of its entry's carrier that end it.
    const LAYOUT_EXTENSIONS_SCAN: &'static ::sce_forge_runtime::codec::ChainScanTable = &::sce_forge_runtime::codec::ChainScanTable::new(
        ::sce_forge_runtime::codec::ChainTable::new(
            ::sce_forge_runtime::codec::ChainEnd::Flag,
            None,
            ::sce_forge_runtime::codec::Span::range(7, 1),
            &[],
            0,
        ),
        0,
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, header), ::sce_forge_runtime::table::Form::Fixed { bytes: 1, order: ::sce_forge_runtime::table::Order::Big, signed: false, into: Some(<u8 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 5, width: 1, from: ::sce_forge_runtime::table::DerivedFrom::Present(1) }, ::sce_forge_runtime::table::Derivation { shift: 7, width: 1, from: ::sce_forge_runtime::table::DerivedFrom::Present(2) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, timestamp), ::sce_forge_runtime::table::Form::Nested { table: <super::timestamp::TimestampParts<'a> as ::sce_forge_runtime::table::TableType>::TABLE, length: None, inputs: &[] }).gated(::sce_forge_runtime::table::Gate::Set(::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 5, mask: 0x1 }), ::sce_forge_runtime::codec::Maybe::<super::timestamp::TimestampParts<'a>>::VALUE_OFFSET),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, extensions), ::sce_forge_runtime::table::Form::Chain { scan: Self::LAYOUT_EXTENSIONS_SCAN, site: &MSG_DEL_EXTENSIONS_SITE, admit: None, kept: &[], entry: <super::ext_entry::ExtEntryParts<'a> as ::sce_forge_runtime::table::TableType>::TABLE, held: <::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1> as ::sce_forge_runtime::table::StatedContainer>::HELD }).gated(::sce_forge_runtime::table::Gate::Set(::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 7, mask: 0x1 }), ::sce_forge_runtime::codec::Maybe::<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1>>::VALUE_OFFSET),
    ];
}

impl<'a> ::sce_forge_runtime::__private::Sealed for MsgDelParts<'a> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<'a> ::sce_forge_runtime::table::TableType for MsgDelParts<'a> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u8>(|v| &v.header);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<super::timestamp::TimestampParts<'a>>>(|v| &v.timestamp);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1>>>(|v| &v.extensions);
        let _: fn(&Self) = |v| {
            let Self { header: _, timestamp: _, extensions: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "msg_del",
                form: ::sce_forge_runtime::table::TableForm::Parts,
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}



/// The admission set `pico` of the document (docs/adr/0199, D1): an
/// unknown mandatory entry refused, the reserved value read, the
/// bytes a known body leaves unread read past.
pub static ADMISSION_PICO: ::sce_forge_runtime::codec::AdmissionSet = ::sce_forge_runtime::codec::AdmissionSet {
    refuse_unknown_mandatory: true,
    refuse_reserved: false,
    refuse_unread_body: false,
    bodies: &[],
};

/// The admission set `strict` of the document (docs/adr/0199, D1): an
/// unknown mandatory entry refused, the reserved value refused, the
/// bytes a known body leaves unread refused.
pub static ADMISSION_STRICT: ::sce_forge_runtime::codec::AdmissionSet = ::sce_forge_runtime::codec::AdmissionSet {
    refuse_unknown_mandatory: true,
    refuse_reserved: true,
    refuse_unread_body: true,
    bodies: &[],
};


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `MsgDelView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait MsgDelHook<'f>: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::timestamp::TimestampHook<'f> + super::ext_entry::ExtEntryHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if entry == <super::ext_entry::ExtEntryView<'f> as ::sce_forge_runtime::table::TableType>::TABLE.key() {
            return Some(<Self as ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>>>::ADMITS);
        }
        if let Some(admits) = <Self as super::timestamp::TimestampHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::ext_entry::ExtEntryHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = entry.as_view::<super::ext_entry::ExtEntryView<'f>>() {
            return Some(<Self as ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>>>::entry(
                self, site, shown, bytes,
            ));
        }
        if let Some(shown) = <Self as super::timestamp::TimestampHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::ext_entry::ExtEntryHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if entry == <super::ext_entry::ExtEntryView<'f> as ::sce_forge_runtime::table::TableType>::TABLE.key() {
            return Some(<Self as ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>>>::admission(self, site));
        }
        if let Some(set) = <Self as super::timestamp::TimestampHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::ext_entry::ExtEntryHook<'f>>::table_admission(self, entry, site) {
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
        if entry == <super::ext_entry::ExtEntryView<'f> as ::sce_forge_runtime::table::TableType>::TABLE.key() {
            <Self as ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>>>::refused(self, site, refused);
            return true;
        }
        <Self as super::timestamp::TimestampHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::ext_entry::ExtEntryHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> MsgDelHook<'f> for H where H: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::timestamp::TimestampHook<'f> + super::ext_entry::ExtEntryHook<'f> {}

/// A `MsgDelHook` as the hook the table of `MsgDelView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct MsgDelTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + MsgDelHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for MsgDelTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as MsgDelHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as MsgDelHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as MsgDelHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as MsgDelHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `MsgDel` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct MsgDelWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for MsgDelWalk {
    type Entry<'b> = MsgDelView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        MsgDelView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: MsgDelHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for MsgDelWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        MsgDelView::read_with(_r, _h)
    }
}

/// How the scan of a chain of `MsgDel` in a body on the build's hot path reads
/// its entries: each by its form held in place, where the walk of its lists reads each
/// by its entry point (docs/adr/0140). No list names it as its type.
#[allow(dead_code)]
pub(super) struct MsgDelHeldWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for MsgDelHeldWalk {
    type Entry<'b> = MsgDelView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        MsgDelView::read_with_inline(_r, &mut ())
    }

    #[inline(always)]
    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {
        <MsgDelWalk as ::sce_forge_runtime::codec::ListWalk<0>>::advance(_e, _s)
    }
}

impl<'f, H: MsgDelHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for MsgDelHeldWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        MsgDelView::read_with_inline(_r, _h)
    }
}

/// The number each carrier of `MsgDel` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for MsgDelView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.header),
            _ => 0,
        }
    }
}
// `MsgDelView` is what a decode of `MsgDel` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `MsgDel` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `MsgDel::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
/// The site the entries of the chain `extensions` are shown to a hook at
/// (docs/adr/0130), which a hook that tells its chains apart names rather
/// than spells (docs/adr/0199, D6).
pub const MSG_DEL_EXTENSIONS_SITE: ::sce_forge_runtime::codec::ChainSite = ::sce_forge_runtime::codec::ChainSite { codec: "msg_del", field: "extensions" };

/// The read of the body of an entry of the identity 0x41 the chain `extensions`
/// knows, by `codec_zenoh_source_info_ext` (docs/adr/0199, D4).
fn read_msg_del_extensions_body_0x41(reader: &mut ::sce_forge_runtime::codec::SceReader<'_>) {
    let _ = super::source_info_ext::SourceInfoExtView::read(reader);
}

/// How `extensions` reads its entries: the walk of every list of `ExtEntryView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type MsgDelExtensionsWalk = super::ext_entry::ExtEntryWalk;

/// What the chain `extensions` adds to the identities it knows (docs/adr/0199):
/// the value of its entries' carrier it reserves and the read of each body a
/// codec of its own reads, which its admission is ruled by.
const MSG_DEL_EXTENSIONS_RULES: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x41, read: read_msg_del_extensions_body_0x41 }]);

/// What the chain `extensions` admits of the entries it reads (docs/adr/0173):
/// the identities it knows, ascending, each with what a second entry of it does;
/// the bits of the entry's carrier an identity is; and the flag that marks an
/// entry mandatory. A participant's read judges each entry by it before its
/// hook is shown the entry.
static MSG_DEL_EXTENSIONS_ADMIT: ::sce_forge_runtime::codec::ChainAdmit = ::sce_forge_runtime::codec::ChainAdmit::new(
    &[(0x41, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last)],
    ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
    ::sce_forge_runtime::codec::Span::range(4, 1),
).ruled(MSG_DEL_EXTENSIONS_RULES);

/// How a view scans the chain `extensions` (docs/adr/0173): where it ends,
/// its depth and the bits of its entry's carrier that end it, as data the
/// runtime's one scan reads, handed beside the site its entries are shown to a
/// hook at.
static MSG_DEL_EXTENSIONS_SCAN: ::sce_forge_runtime::codec::ChainScanTable<&'static ::sce_forge_runtime::codec::ChainAdmit> = ::sce_forge_runtime::codec::ChainScanTable::new(
    ::sce_forge_runtime::codec::ChainTable::new(
        ::sce_forge_runtime::codec::ChainEnd::Flag,
        None,
        ::sce_forge_runtime::codec::Span::range(7, 1),
        &[],
        0,
    ),
    0,
).admitting(&MSG_DEL_EXTENSIONS_ADMIT);
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct MsgDelView<'a> {
    pub header: u8,
    pub timestamp: ::sce_forge_runtime::codec::Maybe<TimestampView<'a>>,
    pub extensions: ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>,
    pub source_info: ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>,
    pub attachment: ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>,
}

impl<'a> Default for MsgDelView<'a> {
    fn default() -> Self {
        Self {
            header: 0x02u8,
            timestamp: Default::default(),
            extensions: Default::default(),
            source_info: Default::default(),
            attachment: Default::default(),
        }
    }
}
#[allow(dead_code)]
impl<'a> MsgDelView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`MsgDelIn::decode`], held as a view. On success the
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
        Self::read_with(cursor, &mut ())
    }

    /// [`Self::read`], each entry of every chain the frame holds, this view's
    /// and those of every body it reads, shown to `_hook` right after the entry
    /// is read (docs/adr/0130). What the hook refuses is the frame's refusal.
    /// The view's default is read into by [`Self::read_into_with`], the one
    /// body of a view that holds a body (docs/adr/0227, amendment of
    /// 2026-12-13), so no second copy of the body is printed here.
    /// A body on the build's hot path reads the same body by
    /// [`Self::read_with_inline`], held in place (docs/adr/0140).
    pub fn read_with<H: MsgDelHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        let mut _out = Self::default();
        Self::read_into_with(cursor, &mut _out, _hook);
        _out
    }

    /// [`Self::read_with`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_with_inline<H: MsgDelHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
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
        let timestamp: Option<TimestampView<'a>>;
        if (header & 0x20u8) != 0 {
            timestamp = Some(TimestampView::read_with_inline(cursor, _hook));
        } else {
            timestamp = Default::default();
        }
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        let mut _slots_extensions: [::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>; 2] = [::sce_forge_runtime::codec::Maybe::none(), ::sce_forge_runtime::codec::Maybe::none()];
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryHeldWalk, _, _, 0>(cursor, &MSG_DEL_EXTENSIONS_SCAN, MSG_DEL_EXTENSIONS_SITE, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, Some(&mut ::sce_forge_runtime::codec::KeepByIdentity::new(&MSG_DEL_EXTENSIONS_ADMIT, 0, &[(0x41, 0), (0x42, 1)], &mut _slots_extensions)));
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
        let [_kept_source_info, _kept_attachment] = _slots_extensions;
        Self {
            header,
            timestamp: timestamp.into(),
            extensions: extensions.into(),
            source_info: _kept_source_info,
            attachment: _kept_attachment,
        }

    }

    /// [`Self::read_into_with`] with `()` for the hook, which is shown
    /// nothing.
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self) {
        Self::read_into_with(cursor, _out, &mut ());
    }

    /// [`Self::read_with`] into `_out`, the place the caller names
    /// (docs/adr/0227): each field is written there once and each body the
    /// view holds, an arm of its variant or an embedded body, is read where it
    /// stands in `_out`, in place where `_out` holds that arm or a present
    /// body already, as a destination read into frame after frame does. An arm
    /// `_out` does not hold, or a gated body it holds none of, is first made
    /// holding its body's default, so each body is read by one call, and this
    /// is the one body of the view (docs/adr/0227, amendment of 2026-12-13).
    /// On a refusal `_out` holds what the reads made of the frame and is not
    /// to be read.
    #[inline(never)]
    pub fn read_into_with<H: MsgDelHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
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
        if (header & 0x20u8) != 0 {
            TimestampView::read_into_with(cursor, _out.timestamp.get_or_insert_with(TimestampView::default), _hook);
        } else {
            _out.timestamp = Default::default();
        }
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        let mut _slots_extensions: [::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>; 2] = [::sce_forge_runtime::codec::Maybe::none(), ::sce_forge_runtime::codec::Maybe::none()];
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryWalk, _, _, 0>(cursor, &MSG_DEL_EXTENSIONS_SCAN, MSG_DEL_EXTENSIONS_SITE, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, Some(&mut ::sce_forge_runtime::codec::KeepByIdentity::new(&MSG_DEL_EXTENSIONS_ADMIT, 0, &[(0x41, 0), (0x42, 1)], &mut _slots_extensions)));
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
        let [_kept_source_info, _kept_attachment] = _slots_extensions;
        _out.header = header;
        _out.extensions = extensions.into();
        _out.source_info = _kept_source_info;
        _out.attachment = _kept_attachment;

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: MsgDelHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`MsgDelIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut MsgDelIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: MsgDelLentStorage {
        _out.header = self.header;
        match self.timestamp.as_option() {
            Some(_b) => _b.into_builder(_out.timestamp.insert(Default::default()))?,
            None => _out.timestamp = Default::default(),
        }
        match self.extensions.as_option() {
            Some(_l) => _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                    for _e in _l.iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?,
            None => _out.extensions = Default::default(),
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`MsgDelIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        MsgDelWire::encode_form(self, w)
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

    pub fn mid(&self) -> u8 {
        self.header & 0x1F
    }

    pub fn t(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn x(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

#[allow(dead_code)]
impl<'a> MsgDelView<'a> {
    /// The fields the view keeps the entry of a known identity of the chain
    /// `extensions` in (docs/adr/0180, D6): each identity, the place of
    /// its field and of the entry within the field's `Maybe`, which the
    /// chain's row names beside its admission.
    const LAYOUT_EXTENSIONS_KEPT: &'static [::sce_forge_runtime::codec::KeptEntry] = &[
        ::sce_forge_runtime::codec::KeptEntry {
            id: 0x41,
            at: ::core::mem::offset_of!(Self, source_info),
            value_at: <::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>>::VALUE_OFFSET,
        },
        ::sce_forge_runtime::codec::KeptEntry {
            id: 0x42,
            at: ::core::mem::offset_of!(Self, attachment),
            value_at: <::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>>::VALUE_OFFSET,
        },
    ];

    /// What the chain `extensions` adds to the identities it knows
    /// (docs/adr/0199): the value of its entries' carrier it reserves and the
    /// read of each body a codec of its own reads, which its admission is
    /// ruled by.
    const LAYOUT_EXTENSIONS_RULES: &'static ::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x41, read: read_msg_del_extensions_body_0x41 }]);

    /// What the chain `extensions` admits of the entries it reads
    /// (docs/adr/0173 decision 5), which the table's read judges each entry by.
    const LAYOUT_EXTENSIONS_ADMIT: &'static ::sce_forge_runtime::codec::ChainAdmit = &::sce_forge_runtime::codec::ChainAdmit::new(
        &[(0x41, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last)],
        ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
        ::sce_forge_runtime::codec::Span::range(4, 1),
    ).ruled(Self::LAYOUT_EXTENSIONS_RULES);

    /// How the table scans the chain `extensions` (docs/adr/0180, D4):
    /// where it ends, its depth and the bits of its entry's carrier that end it.
    const LAYOUT_EXTENSIONS_SCAN: &'static ::sce_forge_runtime::codec::ChainScanTable = &::sce_forge_runtime::codec::ChainScanTable::new(
        ::sce_forge_runtime::codec::ChainTable::new(
            ::sce_forge_runtime::codec::ChainEnd::Flag,
            None,
            ::sce_forge_runtime::codec::Span::range(7, 1),
            &[],
            0,
        ),
        0,
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, header), ::sce_forge_runtime::table::Form::Fixed { bytes: 1, order: ::sce_forge_runtime::table::Order::Big, signed: false, into: Some(<u8 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 5, width: 1, from: ::sce_forge_runtime::table::DerivedFrom::Present(1) }, ::sce_forge_runtime::table::Derivation { shift: 7, width: 1, from: ::sce_forge_runtime::table::DerivedFrom::Present(2) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, timestamp), ::sce_forge_runtime::table::Form::Nested { table: <super::timestamp::TimestampView<'a> as ::sce_forge_runtime::table::TableType>::TABLE, length: None, inputs: &[] }).gated(::sce_forge_runtime::table::Gate::Set(::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 5, mask: 0x1 }), ::sce_forge_runtime::codec::Maybe::<TimestampView<'a>>::VALUE_OFFSET),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, extensions), ::sce_forge_runtime::table::Form::Chain { scan: Self::LAYOUT_EXTENSIONS_SCAN, site: &MSG_DEL_EXTENSIONS_SITE, admit: Some(Self::LAYOUT_EXTENSIONS_ADMIT), kept: Self::LAYOUT_EXTENSIONS_KEPT, entry: <super::ext_entry::ExtEntryView<'a> as ::sce_forge_runtime::table::TableType>::TABLE, held: <Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1> as ::sce_forge_runtime::table::StatedContainer>::HELD }).gated(::sce_forge_runtime::table::Gate::Set(::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 7, mask: 0x1 }), ::sce_forge_runtime::codec::Maybe::<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>::VALUE_OFFSET),
    ];
}

impl<'a> ::sce_forge_runtime::__private::Sealed for MsgDelView<'a> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<'a> ::sce_forge_runtime::table::TableType for MsgDelView<'a> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u8>(|v| &v.header);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<TimestampView<'a>>>(|v| &v.timestamp);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>>(|v| &v.extensions);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>>(|v| &v.source_info);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>>(|v| &v.attachment);
        let _: fn(&Self) = |v| {
            let Self { header: _, timestamp: _, extensions: _, source_info: _, attachment: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "msg_del",
                form: ::sce_forge_runtime::table::TableForm::View,
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}

// SAFETY: every place the table writes as lent is a byte string, a text or a
// list of the view, here and in each view it holds, which borrows the frame of
// `'a`, the view's own lifetime.
unsafe impl<'a> ::sce_forge_runtime::table::TableLayout<'a> for MsgDelView<'a> {}


// ── Owned projection (storage-parameterised native form) ─────────────
// `MsgDel<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `MsgDelOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `MsgDelOwned<Heap>` holds growable
// containers with the declared capacities advisory, `MsgDelOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `MsgDelOwned` alone is the build's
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
// `let v: MsgDelOwned = MsgDelOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `MsgDel<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> MsgDelIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: MsgDelLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`MsgDelOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: MsgDelFrom<'a>>(self) -> Result<MsgDelOwned<S>, CodecError> {
        Ok(MsgDelOwned {
            header: self.header,
            timestamp: self.timestamp.into_option().map(|_v| _v.try_into_owned_in::<S>()).transpose()?.into(),
            extensions: ::sce_forge_runtime::codec::try_collect_optional(self.extensions, |_e| _e.try_into_owned_in::<S>())?,
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: MsgDelStorage> MsgDelOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<MsgDelIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut MsgDelIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        _out.header = self.header;
        match self.timestamp.as_option() {
            Some(_v) => _v.as_borrowed_into(_out.timestamp.insert(Default::default())),
            None => _out.timestamp = Default::default(),
        }
        match self.extensions.as_option() {
            Some(_l) => _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, _l.inner(), |_e| Ok(_e.as_borrowed())))?,
            None => _out.extensions = Default::default(),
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
    pub fn transcode_in<D: for<'x> MsgDelFrom<'x>>(&self) -> Result<MsgDelOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `MsgDel` asks of a storage profile
/// beside MsgDelStorage: that it is an origin profile, and
/// that each byte string and text of `MsgDel` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait MsgDelOrigin: MsgDelStorage + ::sce_forge_runtime::codec::OriginStorage + super::timestamp::TimestampOrigin + super::ext_entry::ExtEntryOrigin {}

impl<S: MsgDelStorage + ::sce_forge_runtime::codec::OriginStorage + super::timestamp::TimestampOrigin + super::ext_entry::ExtEntryOrigin> MsgDelOrigin for S {}

#[allow(dead_code)]
impl<'a, D> MsgDelIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: MsgDelLentStorage {
    /// Project this borrowed view into an owned [`MsgDelOwned`]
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
    pub fn try_into_owned_in_origin<S: MsgDelOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<MsgDelOwned<S>, CodecError> {
        Ok(MsgDelOwned {
            header: self.header,
            timestamp: self.timestamp.into_option().map(|_v| _v.try_into_owned_in_origin::<S>(origin)).transpose()?.into(),
            extensions: ::sce_forge_runtime::codec::try_collect_optional(self.extensions, |_e| _e.try_into_owned_in_origin::<S>(origin))?,
        })
    }
}