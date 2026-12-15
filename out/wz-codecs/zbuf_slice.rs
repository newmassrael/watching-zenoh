// SCE-MAP: zbuf_slice:50 :: _forge_body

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


// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
/// The field `bytes` of `ZbufSlice`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct ZbufSliceBytesField;

impl ::sce_forge_runtime::codec::HoldsBytes<ZbufSliceBytesField> for ::sce_forge_runtime::codec::Inline {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<4294967295, ::sce_forge_runtime::portable::Inline>;
}


/// What `ZbufSliceIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait ZbufSliceStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<ZbufSliceBytesField> {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<ZbufSliceBytesField>> ZbufSliceStorage for S {}

/// What `ZbufSliceIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `ZbufSlice` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait ZbufSliceLentStorage: ::core::fmt::Debug + Clone + PartialEq {}

impl<D: ::core::fmt::Debug + Clone + PartialEq> ZbufSliceLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside ZbufSliceStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (ZbufSliceStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait ZbufSliceFrom<'f>: ZbufSliceStorage + ::sce_forge_runtime::codec::StoresBytes<'f, ZbufSliceBytesField> {
    /// Read a `ZbufSliceIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> ZbufSliceIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut ZbufSliceIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: ZbufSliceStorage + ::sce_forge_runtime::codec::StoresBytes<'f, ZbufSliceBytesField>> ZbufSliceFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> ZbufSliceIn<S> {
        ZbufSliceIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut ZbufSliceIn<S>) {
        ZbufSliceIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `ZbufSliceIn`, or of a codec it holds, asks of a
/// storage profile beside ZbufSliceStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait ZbufSliceStated: ZbufSliceStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesBytes<ZbufSliceBytesField> {}

impl<S: ZbufSliceStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesBytes<ZbufSliceBytesField>> ZbufSliceStated for S {}

/// What an encode of `ZbufSliceIn` asks of a storage profile beside
/// ZbufSliceStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (ZbufSliceStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait ZbufSliceWrite: ZbufSliceStorage {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &ZbufSliceIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: ZbufSliceStorage> ZbufSliceWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &ZbufSliceIn<S>, w: &mut K) -> Result<(), K::Error> {
        ZbufSliceWire::write_printed(value, w)
    }
}
// `ZbufSliceIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `ZbufSlice<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `ZbufSliceOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct ZbufSliceIn<S: ZbufSliceStorage> {
    pub kind: u32,
    pub len: u64,
    pub bytes: ::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsBytes<ZbufSliceBytesField>>::Bytes, 4294967295>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type ZbufSlice<'a> = ZbufSliceIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type ZbufSliceOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = ZbufSliceIn<S>;

impl<S: ZbufSliceStorage> Default for ZbufSliceIn<S> {
    fn default() -> Self {
        Self {
            kind: Default::default(),
            len: Default::default(),
            bytes: Default::default(),
        }
    }
}

#[allow(dead_code)]
impl<S: ZbufSliceStated> ZbufSliceIn<S> {
    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, kind), ::sce_forge_runtime::table::Form::ZInt { bits: 32, into: Some(<u32 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, len), ::sce_forge_runtime::table::Form::ZInt { bits: 64, into: Some(<u64 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 0, width: 64, from: ::sce_forge_runtime::table::DerivedFrom::Count(2) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, bytes), ::sce_forge_runtime::table::Form::Bytes { count: ::sce_forge_runtime::table::Count::Kept { of: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 0, mask: u64::MAX }, plus: 0 }, bound: ::sce_forge_runtime::table::Bound::new(0, 4294967295), held: <S as ::sce_forge_runtime::table::StatesBytes<ZbufSliceBytesField>>::BYTES }),
    ];
}

impl<S: ZbufSliceStated> ::sce_forge_runtime::__private::Sealed for ZbufSliceIn<S> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<S: ZbufSliceStated> ::sce_forge_runtime::table::TableType for ZbufSliceIn<S> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u32>(|v| &v.kind);
        ::sce_forge_runtime::table::place_is::<Self, u64>(|v| &v.len);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsBytes<ZbufSliceBytesField>>::Bytes, 4294967295>>(|v| &v.bytes);
        let _: fn(&Self) = |v| {
            let Self { kind: _, len: _, bytes: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "zbuf_slice",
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
unsafe impl<'f, S: ZbufSliceStated + ::sce_forge_runtime::table::LendsFor<'f>> ::sce_forge_runtime::table::TableLayout<'f> for ZbufSliceIn<S> {}


#[allow(dead_code)]
impl<S: ZbufSliceStorage> ZbufSliceIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: ZbufSliceFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: ZbufSliceFrom<'f> {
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
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: ZbufSliceFrom<'f> {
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
        let kind = cursor.read_vle_u32();
        let len = cursor.read_vle_u64();
        let bytes = {
            let _len = len;
            if _len > 4294967295 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = cursor.settle(usize::try_from(_len).map_err(|_| CodecError::NeedMoreBytes));
            cursor.take_slice(_n)
        };
        let bytes = cursor.settle(::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(bytes)).ok_or(CodecError::LengthOutOfRange));
        let bytes = cursor.hold(bytes.store::<S, ZbufSliceBytesField>());
        _out.kind = kind;
        _out.len = len;
        _out.bytes = bytes;

    }

    /// [`Self::read_into`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_into_inline<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: ZbufSliceFrom<'f> {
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
        let kind = cursor.read_vle_u32_inline();
        let len = cursor.read_vle_u64_inline();
        let bytes = {
            let _len = len;
            if _len > 4294967295 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = cursor.settle(usize::try_from(_len).map_err(|_| CodecError::NeedMoreBytes));
            cursor.take_slice(_n)
        };
        let bytes = cursor.settle(::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(bytes)).ok_or(CodecError::LengthOutOfRange));
        let bytes = cursor.hold(bytes.store::<S, ZbufSliceBytesField>());
        _out.kind = kind;
        _out.len = len;
        _out.bytes = bytes;

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: ZbufSliceFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read_into_inline`] of a value of its own: a list's entry, which the
    /// list then holds.
    #[inline(always)]
    pub fn read_inline<'f>(cursor: &mut SceReader<'f>) -> Self where S: ZbufSliceFrom<'f> {
        let mut _out = Self::default();
        Self::read_into_inline(cursor, &mut _out);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): `ZbufSlice` is its own view and holds no chain,
    /// so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_with<'f, H>(cursor: &mut SceReader<'f>, _hook: &mut H) -> Self where S: ZbufSliceFrom<'f> {
        Self::read(cursor)
    }

    /// [`Self::read_inline`], under the name every view reads with a chain hook
    /// (docs/adr/0130): `ZbufSlice` is its own view and holds no chain,
    /// so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_with_inline<'f, H>(cursor: &mut SceReader<'f>, _hook: &mut H) -> Self where S: ZbufSliceFrom<'f> {
        Self::read_inline(cursor)
    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook (docs/adr/0227): `ZbufSlice` is its own view
    /// and holds no chain, so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_into_with<'f, H>(cursor: &mut SceReader<'f>, _out: &mut Self, _hook: &mut H) where S: ZbufSliceFrom<'f> {
        Self::read_into(cursor, _out);
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: ZbufSliceWrite {
        ZbufSliceWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: ZbufSliceWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// The forms of `ZbufSlice` its printed body writes, each read through these
/// accessors and written by the form the build gives the codec. A length,
/// a count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`ZbufSliceSource`], by filling the
/// parts ([`ZbufSliceParts::of`]).
#[doc(hidden)]
pub trait ZbufSliceForm: ::sce_forge_runtime::__private::Form {
    /// The `kind` field.
    fn kind(&self) -> u32;
    /// The `bytes` field.
    fn bytes(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;

    /// The value read into the parts ([`ZbufSliceParts`]), handed to `then`: the
    /// one form the printed body of a codec that lowers its values writes
    /// (docs/adr/0058).
    fn lowered<R>(&self, then: impl FnOnce(&ZbufSliceParts<'_>) -> R) -> R;
}

impl<T: ZbufSliceForm + ?Sized> ZbufSliceForm for &T {
    fn kind(&self) -> u32 {
        (**self).kind()
    }
    fn bytes(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295> {
        (**self).bytes()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
    fn lowered<R>(&self, then: impl FnOnce(&ZbufSliceParts<'_>) -> R) -> R {
        (**self).lowered(then)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `ZbufSlice` says: its presented fields, each in the type
/// its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`ZbufSliceParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait ZbufSliceSource {
    /// The `kind` field.
    fn kind(&self) -> u32;
    /// The `bytes` field.
    fn bytes(&self) -> ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'_>, 4294967295>;
}

/// A value of `ZbufSlice` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct ZbufSliceParts<'a> {
    /// The `kind` field.
    pub kind: u32,
    /// The `bytes` field.
    pub bytes: ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'a>, 4294967295>,
}

impl<'a> ::sce_forge_runtime::__private::Form for ZbufSliceParts<'a> {}

impl<'a> ZbufSliceForm for ZbufSliceParts<'a> {
    fn kind(&self) -> u32 {
        self.kind
    }
    fn bytes(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295> {
        self.bytes
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ZbufSliceWire::write_printed(self, w)
    }
    fn lowered<R>(&self, then: impl FnOnce(&ZbufSliceParts<'_>) -> R) -> R {
        then(self)
    }
}

#[allow(dead_code)]
impl<'a> ZbufSliceParts<'a> {
    /// The parts of what `src` says, each accessor of [`ZbufSliceSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: ZbufSliceSource + ?Sized>(src: &'a S) -> Self {
        Self {
            kind: src.kind(),
            bytes: src.bytes(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ZbufSliceWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl<'a> ZbufSliceParts<'a> {
    /// The least value of `ZbufSlice`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        kind: 0,
        bytes: <::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'a>, 4294967295>>::empty(),
    };
}

impl<S: ZbufSliceWrite> ::sce_forge_runtime::__private::Form for ZbufSliceOwned<S> {}

impl<S: ZbufSliceWrite> ZbufSliceForm for ZbufSliceOwned<S> {
    fn kind(&self) -> u32 {
        self.kind
    }
    fn bytes(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295> {
        self.bytes.as_bytes()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ZbufSliceWire::write_printed(self, w)
    }
    fn lowered<R>(&self, then: impl FnOnce(&ZbufSliceParts<'_>) -> R) -> R {
        let _r_bytes = self.bytes.as_bytes();
        then(&ZbufSliceParts { kind: self.kind, bytes: ::sce_forge_runtime::codec::Bounded::lent(&_r_bytes), })
    }
}

/// The codec `ZbufSlice` itself: what writes a form of its value (its value,
/// its view or its parts, [`ZbufSliceParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ZbufSliceWire;

#[allow(dead_code)]
impl ZbufSliceWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `ZbufSlice::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: ZbufSliceForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    /// `src` is read once into its parts, whatever form it is in, and the
    /// wire is written from that one form (`write_parts`).
    #[doc(hidden)]
    pub fn write_printed<S: ZbufSliceForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        src.lowered(|_p| Self::write_parts(_p, w))
    }

    /// The wire of `src`, the one form every form of this codec is read
    /// into: one writer for each sink, however many forms are written.
    #[inline(never)]
    fn write_parts<K: SceSink>(src: &ZbufSliceParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _n_d_len_0: usize = src.bytes().len();
        let _d_len: u64 = ::sce_forge_runtime::codec::widen_usize(_n_d_len_0);
        w.write_vle_u32(src.kind())?;
        w.write_vle_u64(_d_len)?;
        src.bytes().write_to(w)?;
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    pub fn size_of<S: ZbufSliceForm + ?Sized>(src: &S) -> usize {
        src.lowered(Self::size_parts)
    }

    /// The bytes the parts writer writes for the parts `src`.
    #[allow(unused_variables, unused_assignments)]
    fn size_parts(src: &ZbufSliceParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _n_d_len_0: usize = src.bytes().len();
        let _d_len: u64 = ::sce_forge_runtime::codec::widen_usize(_n_d_len_0);
        _n += ::sce_forge_runtime::codec::vle_width(u64::from(src.kind()), 32);
        _n += ::sce_forge_runtime::codec::vle_width(_d_len, 64);
        _n += src.bytes().len();
        _n
    }
}

impl<S: ZbufSliceForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for ZbufSliceWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as ZbufSliceForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl ZbufSliceWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: ZbufSliceForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: ZbufSliceForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as ZbufSliceForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


#[allow(dead_code)]
impl<'a> ZbufSliceParts<'a> {
    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, kind), ::sce_forge_runtime::table::Form::ZInt { bits: 32, into: Some(<u32 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }),
        ::sce_forge_runtime::table::CodecRow::new(0, ::sce_forge_runtime::table::Form::ZInt { bits: 64, into: None }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 0, width: 64, from: ::sce_forge_runtime::table::DerivedFrom::Count(2) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, bytes), ::sce_forge_runtime::table::Form::Run { count: ::sce_forge_runtime::table::Count::Kept { of: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 0, mask: u64::MAX }, plus: 0 }, bound: ::sce_forge_runtime::table::Bound::new(0, 4294967295) }),
    ];
}

impl<'a> ::sce_forge_runtime::__private::Sealed for ZbufSliceParts<'a> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<'a> ::sce_forge_runtime::table::TableType for ZbufSliceParts<'a> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u32>(|v| &v.kind);
        ::sce_forge_runtime::table::place_is::<Self, ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'a>, 4294967295>>(|v| &v.bytes);
        let _: fn(&Self) = |v| {
            let Self { kind: _, bytes: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "zbuf_slice",
                form: ::sce_forge_runtime::table::TableForm::Parts,
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}



// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `ZbufSliceView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait ZbufSliceHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, _entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        None
    }

    /// Show `entry`, an entry of the chain `site` the view's table read, to the
    /// `ChainHook` of its type; `None` for an entry of a type no chain the read
    /// reaches holds.
    #[doc(hidden)]
    fn show_table_entry(
        &mut self,
        _site: ::sce_forge_runtime::codec::ChainSite,
        _bytes: &'f [u8],
        _entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Option<Result<(), ::sce_forge_runtime::codec::EntryRefused>> {
        None
    }

    /// The set of rules the `ChainHook` of the type of `entry` judges the entries
    /// of the chain `site` by (docs/adr/0199, D1); `None` for an entry of a type no
    /// chain the read reaches holds.
    #[doc(hidden)]
    fn table_admission(
        &self,
        _entry: &'static ::sce_forge_runtime::table::TableKey,
        _site: ::sce_forge_runtime::codec::ChainSite,
    ) -> Option<&'static ::sce_forge_runtime::codec::AdmissionSet> {
        None
    }

    /// Hand `refused`, the entry of the chain `site` its admission refused, to the
    /// `ChainHook` of the type of `entry` (docs/adr/0199, D5); false for an entry of
    /// a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_refused(
        &mut self,
        _entry: &'static ::sce_forge_runtime::table::TableKey,
        _site: ::sce_forge_runtime::codec::ChainSite,
        _refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) -> bool {
        false
    }
}

impl<'f, H: ?Sized> ZbufSliceHook<'f> for H {}

/// A `ZbufSliceHook` as the hook the table of `ZbufSliceView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct ZbufSliceTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + ZbufSliceHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for ZbufSliceTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as ZbufSliceHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as ZbufSliceHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as ZbufSliceHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as ZbufSliceHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `ZbufSlice` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct ZbufSliceWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for ZbufSliceWalk {
    type Entry<'b> = ZbufSliceView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        ZbufSliceView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: ZbufSliceHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for ZbufSliceWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        ZbufSliceView::read_with(_r, _h)
    }
}

/// How the scan of a chain of `ZbufSlice` in a body on the build's hot path reads
/// its entries: each by its form held in place, where the walk of its lists reads each
/// by its entry point (docs/adr/0140). No list names it as its type.
#[allow(dead_code)]
pub(super) struct ZbufSliceHeldWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for ZbufSliceHeldWalk {
    type Entry<'b> = ZbufSliceView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        ZbufSliceView::read_with_inline(_r, &mut ())
    }

    #[inline(always)]
    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {
        <ZbufSliceWalk as ::sce_forge_runtime::codec::ListWalk<0>>::advance(_e, _s)
    }
}

impl<'f, H: ZbufSliceHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for ZbufSliceHeldWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        ZbufSliceView::read_with_inline(_r, _h)
    }
}

/// The number each carrier of `ZbufSlice` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for ZbufSliceView<'a> {
    #[inline]
    fn carrier(&self, _field: u8) -> u64 {
        0
    }
}
// `ZbufSlice` holds no bounded list, embedded body or variant, so a
// view of it would hold what it holds. Its view is the codec itself under the
// name every codec's view has, which lets a codec that embeds, lists or
// dispatches to it name `ZbufSliceView` whatever kind of codec it is.
#[allow(dead_code)]
pub type ZbufSliceView<'a> = ZbufSlice<'a>;

#[allow(dead_code)]
impl<'a> ZbufSlice<'a> {
    /// Fill `_out` with what this value says, as the view of any other codec
    /// does (`ZbufSliceView` is this type, so it takes part in the same
    /// call).
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    // A codec with no list holds every field alike at every profile, so the
    // value at any `D` is filled field by field (docs/adr/0077 §7).
    pub fn into_builder<D>(&self, _out: &mut ZbufSliceIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: ZbufSliceLentStorage {
        _out.kind = self.kind;
        _out.len = self.len;
        _out.bytes = self.bytes;
        Ok(())
    }
}

// ── Owned projection (storage-parameterised native form) ─────────────
// `ZbufSlice<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `ZbufSliceOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `ZbufSliceOwned<Heap>` holds growable
// containers with the declared capacities advisory, `ZbufSliceOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `ZbufSliceOwned` alone is the build's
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
// `let v: ZbufSliceOwned = ZbufSliceOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `ZbufSlice<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> ZbufSliceIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: ZbufSliceLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`ZbufSliceOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: ZbufSliceFrom<'a>>(self) -> Result<ZbufSliceOwned<S>, CodecError> {
        Ok(ZbufSliceOwned {
            kind: self.kind,
            len: self.len,
            bytes: self.bytes.store::<S, ZbufSliceBytesField>()?,
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<ZbufSliceOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: ZbufSliceStorage> ZbufSliceOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    pub fn as_borrowed(&self) -> ZbufSliceIn<::sce_forge_runtime::codec::Lent<'_, S>> {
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
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut ZbufSliceIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        _out.kind = self.kind;
        _out.len = self.len;
        _out.bytes = self.bytes.as_bytes();
        
    }

    /// Move this value to a different storage profile — growable to inline
    /// when handing it to a path that must not allocate, or inline to
    /// growable when it is leaving that path.
    ///
    /// A checked projection through the borrowed view, not a re-decode: the
    /// bytes are copied once and every destination capacity is enforced, so
    /// a value that cannot fit the target profile is rejected here rather
    /// than truncated.
    pub fn transcode_in<D: for<'x> ZbufSliceFrom<'x>>(&self) -> Result<ZbufSliceOwned<D>, CodecError> {
        self.as_borrowed().try_into_owned_in::<D>()
    }
}

/// What the origin projection of `ZbufSlice` asks of a storage profile
/// beside ZbufSliceStorage: that it is an origin profile, and
/// that each byte string and text of `ZbufSlice` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait ZbufSliceOrigin: ZbufSliceStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<ZbufSliceBytesField> {}

impl<S: ZbufSliceStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<ZbufSliceBytesField>> ZbufSliceOrigin for S {}

#[allow(dead_code)]
impl<'a, D> ZbufSliceIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: ZbufSliceLentStorage {
    /// Project this borrowed view into an owned [`ZbufSliceOwned`]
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
    pub fn try_into_owned_in_origin<S: ZbufSliceOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<ZbufSliceOwned<S>, CodecError> {
        Ok(ZbufSliceOwned {
            kind: self.kind,
            len: self.len,
            bytes: ::sce_forge_runtime::codec::Bounded::from_built(<S as ::sce_forge_runtime::codec::OriginBytes<ZbufSliceBytesField>>::bytes_from(origin, self.bytes.into_inner().as_slice()))?,
        })
    }
}