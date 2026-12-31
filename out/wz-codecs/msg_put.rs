// SCE-GENERATED — DO NOT EDIT
// source-hash: d37280b2dba8b954ba0c1656fcc519d31c29e09f034a0830150f2a5388183e05
// source: msg_put.scxml
// SCE-MAP: msg_put.scxml:142 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xd37280b2dba8b954;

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
use super::encoding::EncodingView;
use super::zbuf_slice::ZbufSliceView;

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::timestamp::TimestampOwned;
use super::encoding::EncodingOwned;
use super::ext_entry::ExtEntryOwned;
use super::zbuf_slice::ZbufSliceOwned;
/// The field `extensions` of `MsgPut`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct MsgPutExtensionsField;

// `Inline` does not answer for `extensions`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// The field `payload` of `MsgPut`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct MsgPutPayloadField;

impl ::sce_forge_runtime::codec::HoldsBytes<MsgPutPayloadField> for ::sce_forge_runtime::codec::Inline {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<4294967295, ::sce_forge_runtime::portable::Inline>;
}


/// The field `slices` of `MsgPut`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct MsgPutSlicesField;

impl ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField> for ::sce_forge_runtime::codec::Inline {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 4294967295, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}


/// What `MsgPutIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait MsgPutStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField> + ::sce_forge_runtime::codec::HoldsBytes<MsgPutPayloadField> + ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField> + super::timestamp::TimestampStorage + super::encoding::EncodingStorage + super::ext_entry::ExtEntryStorage + super::zbuf_slice::ZbufSliceStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField> + ::sce_forge_runtime::codec::HoldsBytes<MsgPutPayloadField> + ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField> + super::timestamp::TimestampStorage + super::encoding::EncodingStorage + super::ext_entry::ExtEntryStorage + super::zbuf_slice::ZbufSliceStorage> MsgPutStorage for S {}

/// What `MsgPutIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `MsgPut` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait MsgPutLentStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField> + ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField> + super::timestamp::TimestampLentStorage + super::encoding::EncodingLentStorage + super::ext_entry::ExtEntryLentStorage + super::zbuf_slice::ZbufSliceLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField> + ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField> + super::timestamp::TimestampLentStorage + super::encoding::EncodingLentStorage + super::ext_entry::ExtEntryLentStorage + super::zbuf_slice::ZbufSliceLentStorage> MsgPutLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside MsgPutStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (MsgPutStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait MsgPutFrom<'f>: MsgPutStorage + ::sce_forge_runtime::codec::StoresBytes<'f, MsgPutPayloadField> + super::timestamp::TimestampFrom<'f> + super::encoding::EncodingFrom<'f> + super::ext_entry::ExtEntryFrom<'f> + super::zbuf_slice::ZbufSliceFrom<'f> {
    /// Read a `MsgPutIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> MsgPutIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut MsgPutIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: MsgPutStorage + ::sce_forge_runtime::codec::StoresBytes<'f, MsgPutPayloadField> + super::timestamp::TimestampFrom<'f> + super::encoding::EncodingFrom<'f> + super::ext_entry::ExtEntryFrom<'f> + super::zbuf_slice::ZbufSliceFrom<'f>> MsgPutFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> MsgPutIn<S> {
        MsgPutIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut MsgPutIn<S>) {
        MsgPutIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `MsgPutIn`, or of a codec it holds, asks of a
/// storage profile beside MsgPutStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait MsgPutStated: MsgPutStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<MsgPutExtensionsField> + ::sce_forge_runtime::table::StatesBytes<MsgPutPayloadField> + ::sce_forge_runtime::table::StatesList<MsgPutSlicesField> + super::timestamp::TimestampStated + super::encoding::EncodingStated + super::ext_entry::ExtEntryStated + super::zbuf_slice::ZbufSliceStated {}

impl<S: MsgPutStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<MsgPutExtensionsField> + ::sce_forge_runtime::table::StatesBytes<MsgPutPayloadField> + ::sce_forge_runtime::table::StatesList<MsgPutSlicesField> + super::timestamp::TimestampStated + super::encoding::EncodingStated + super::ext_entry::ExtEntryStated + super::zbuf_slice::ZbufSliceStated> MsgPutStated for S {}

/// What an encode of `MsgPutIn` asks of a storage profile beside
/// MsgPutStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (MsgPutStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait MsgPutWrite: MsgPutStorage + super::timestamp::TimestampWrite + super::encoding::EncodingWrite + super::ext_entry::ExtEntryWrite + super::zbuf_slice::ZbufSliceWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &MsgPutIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: MsgPutStorage + super::timestamp::TimestampWrite + super::encoding::EncodingWrite + super::ext_entry::ExtEntryWrite + super::zbuf_slice::ZbufSliceWrite> MsgPutWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &MsgPutIn<S>, w: &mut K) -> Result<(), K::Error> {
        MsgPutWire::write_printed(value, w)
    }
}
/// The group `MsgPutExtensionsHas0x12` as `MsgPutOwned` holds it, in the storage
/// profile `S`.
#[allow(dead_code)]
pub type MsgPutExtensionsHas0x12Owned<S> = MsgPutExtensionsHas0x12<<S as ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField>>::List<ExtEntryOwned<S>>, ::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField>>::List<ZbufSliceOwned<S>>, 4294967295>, ::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsBytes<MsgPutPayloadField>>::Bytes, 4294967295>>;

// `MsgPutIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `MsgPut<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `MsgPutOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct MsgPutIn<S: MsgPutStorage> {
    pub header: u8,
    pub timestamp: ::sce_forge_runtime::codec::Maybe<TimestampOwned<S>>,
    pub encoding: ::sce_forge_runtime::codec::Maybe<EncodingOwned<S>>,
    pub extensions_has_0x12: MsgPutExtensionsHas0x12Owned<S>,
    pub payload_len: ::sce_forge_runtime::codec::Maybe<u64>,
    pub slice_count: ::sce_forge_runtime::codec::Maybe<u32>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `MsgPutIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type MsgPutOwned<S> = MsgPutIn<S>;

impl<S: MsgPutStorage> Default for MsgPutIn<S> {
    fn default() -> Self {
        Self {
            header: 0x01u8,
            timestamp: Default::default(),
            encoding: Default::default(),
            extensions_has_0x12: Default::default(),
            payload_len: Default::default(),
            slice_count: Default::default(),
        }
    }
}

// `MsgPut` is not a table of its value's layout (docs/adr/0180, D1):
// a gate decides a group of its fields, which no table states, so every build reads and writes it by its printed body.

/// How the chain `extensions` is read (docs/adr/0136): where it ends, and
/// how each entry is read, what it carries to the next and the kinds the
/// gates ask of it, each a part of this type, so the runtime's read of the
/// chain calls each by name.
#[allow(dead_code)]
pub struct MsgPutExtensionsChain;

impl ::sce_forge_runtime::codec::ChainEnds for MsgPutExtensionsChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = ::sce_forge_runtime::codec::ChainEnd::Flag;
    const DEPTH: Option<u32> = None;
}

impl<'f, S: MsgPutFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0> for MsgPutExtensionsChain {
    type Kinds = Self;

    #[inline]
    fn read(_r: &mut SceReader<'f>, _a: &[u8; 0]) -> ExtEntryOwned<S> {
        ExtEntryOwned::<S>::read(_r)
    }

    fn follows(_e: &ExtEntryOwned<S>) -> bool {
        _e.z()
    }
}

impl<S: MsgPutStorage> ::sce_forge_runtime::codec::EntryKinds<ExtEntryOwned<S>> for MsgPutExtensionsChain {
    const COUNT: usize = 1;

    fn is(_e: &ExtEntryOwned<S>, kind: usize) -> bool {
        match kind {
            0 => (u64::from(_e.header) & 127u64) == 18u64,
            _ => false,
        }
    }
}

/// How the chain `extensions` is read by the form held in place of this
/// codec's body (docs/adr/0140): as [`MsgPutExtensionsChain`] reads it, each entry read
/// by its form held in place.
#[allow(dead_code)]
struct MsgPutExtensionsHeldChain;

impl ::sce_forge_runtime::codec::ChainEnds for MsgPutExtensionsHeldChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = <MsgPutExtensionsChain as ::sce_forge_runtime::codec::ChainEnds>::END;
    const DEPTH: Option<u32> = <MsgPutExtensionsChain as ::sce_forge_runtime::codec::ChainEnds>::DEPTH;
}

impl<'f, S: MsgPutFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0> for MsgPutExtensionsHeldChain {
    type Kinds = MsgPutExtensionsChain;

    #[inline]
    fn read(_r: &mut SceReader<'f>, _a: &[u8; 0]) -> ExtEntryOwned<S> {
        ExtEntryOwned::<S>::read_inline(_r)
    }

    fn follows(_e: &ExtEntryOwned<S>) -> bool {
        <MsgPutExtensionsChain as ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0>>::follows(_e)
    }
}

#[allow(dead_code)]
impl<S: MsgPutStorage> MsgPutIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: MsgPutFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: MsgPutFrom<'f> {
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
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: MsgPutFrom<'f> {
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
        if (header & 0x40u8) != 0 {
            EncodingOwned::<S>::read_into(cursor, _out.encoding.get_or_insert_with(EncodingOwned::<S>::default));
        } else {
            _out.encoding = Default::default();
        }
        // The arm is installed before its chain is read, and the chain read
        // where the arm holds it; a chain of other kinds is read again into
        // the arm they name. Past what the profile holds the chain keeps an
        // entry of each kind it read while it has room for one of each, and
        // the decode reads on (docs/adr/0077 §7).
        let _extensions_at = cursor.mark();
        let mut _has_extensions_18 = false;
        let mut _extensions_first = true;
        loop {
            let mut _found_extensions = [false; 1];
            let mut _extensions_fill = |_vec: &mut <S as ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField>>::List<ExtEntryOwned<S>>| -> Result<(), CodecError> {
                ::sce_forge_runtime::codec::read_chain_into::<MsgPutExtensionsChain, _, 0>(cursor, _vec, [], &mut _found_extensions)
            };
            let (_extensions_settled, _extensions_full) = if (header & 0x80u8) != 0 {
                if _has_extensions_18 { { let _read = ::sce_forge_runtime::codec::decode_placed_in(&mut _out.extensions_has_0x12, |_c| MsgPutExtensionsHas0x12::Has0x12 { extensions: _c, slices: Default::default() }, |_g| match _g { MsgPutExtensionsHas0x12::Has0x12 { extensions: _c, .. } => Some(_c), _ => None }, &mut _extensions_fill); cursor.settle(_read) } } else { { let _read = ::sce_forge_runtime::codec::decode_chain_in(&mut _out.extensions_has_0x12, |_c| MsgPutExtensionsHas0x12::NotHas0x12 { extensions: Some(_c), payload: Default::default() }, |_g| match _g { MsgPutExtensionsHas0x12::NotHas0x12 { extensions: Some(_c), .. } => Some(_c), _ => None }, &mut _extensions_fill); cursor.settle(_read) } }
            } else {
                if _has_extensions_18 { cursor.fail(CodecError::PresentIfMismatch) } else { _out.extensions_has_0x12 = MsgPutExtensionsHas0x12::NotHas0x12 { extensions: None, payload: Default::default() } }
                (true, false)
            };
            _has_extensions_18 = _found_extensions[0];
            if _extensions_settled || cursor.failed() {
                if _extensions_full {
                    cursor.note_capacity();
                }
                break;
            }
            if !_extensions_first {
                // Read again into the arm its kinds name, the chain holds them
                // all unless it had no room for one of each: the value cannot
                // hold the arm the frame names.
                if _extensions_full {
                    cursor.fail(CodecError::CapacityExceeded);
                    break;
                }
                cursor.fail(CodecError::PresentIfMismatch);
                break;
            }
            _extensions_first = false;
            cursor.rewind(_extensions_at);
        }
        let payload_len = if !_has_extensions_18 {
            let _v = cursor.read_vle_u64();
            Some(_v)
        } else {
            None
        };
        let payload = if let Some(_len) = payload_len {
            if _len > 4294967295 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = cursor.settle(usize::try_from(_len).map_err(|_| CodecError::NeedMoreBytes));
            Some(cursor.take_slice(_n))
        } else {
            None
        };
        let payload = cursor.settle(payload.map(|_v| ::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(_v)).ok_or(CodecError::LengthOutOfRange)).transpose());
        let payload = cursor.hold(payload.map(|_v| _v.store::<S, MsgPutPayloadField>()).transpose());
        let slice_count = if _has_extensions_18 {
            let _v = cursor.read_vle_u32();
            Some(_v)
        } else {
            None
        };
        if let MsgPutExtensionsHas0x12::Has0x12 { slices: _p, .. } = &mut _out.extensions_has_0x12 {
            if let Some(_n) = slice_count {
            cursor.hold_with(|cursor| _p.refill(|_vec| {
                let mut _full = false;
                for _ in 0.._n {
                    if cursor.failed() { break; }
                    let _entry = ZbufSliceOwned::<S>::read(cursor);
                    ::sce_forge_runtime::codec::push_keeping::<_, ::sce_forge_runtime::codec::NoKinds>(_vec, _entry, &mut _full);
                }
                if _full {
                    return Err(CodecError::CapacityExceeded);
                }
                Ok(())
            }));
        } else {
            cursor.fail(CodecError::PresentIfMismatch);
        }
        }
        _out.header = header;
        if let MsgPutExtensionsHas0x12::NotHas0x12 { payload: _p_payload, .. } = &mut _out.extensions_has_0x12 {
            *_p_payload = payload.unwrap_or_default();
        }
        _out.payload_len = payload_len.into();
        _out.slice_count = slice_count.into();

    }

    /// [`Self::read_into`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_into_inline<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: MsgPutFrom<'f> {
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
        if (header & 0x40u8) != 0 {
            EncodingOwned::<S>::read_into_inline(cursor, _out.encoding.get_or_insert_with(EncodingOwned::<S>::default));
        } else {
            _out.encoding = Default::default();
        }
        // The arm is installed before its chain is read, and the chain read
        // where the arm holds it; a chain of other kinds is read again into
        // the arm they name. Past what the profile holds the chain keeps an
        // entry of each kind it read while it has room for one of each, and
        // the decode reads on (docs/adr/0077 §7).
        let _extensions_at = cursor.mark();
        let mut _has_extensions_18 = false;
        let mut _extensions_first = true;
        loop {
            let mut _found_extensions = [false; 1];
            let mut _extensions_fill = |_vec: &mut <S as ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField>>::List<ExtEntryOwned<S>>| -> Result<(), CodecError> {
                ::sce_forge_runtime::codec::read_chain_into::<MsgPutExtensionsHeldChain, _, 0>(cursor, _vec, [], &mut _found_extensions)
            };
            let (_extensions_settled, _extensions_full) = if (header & 0x80u8) != 0 {
                if _has_extensions_18 { { let _read = ::sce_forge_runtime::codec::decode_placed_in(&mut _out.extensions_has_0x12, |_c| MsgPutExtensionsHas0x12::Has0x12 { extensions: _c, slices: Default::default() }, |_g| match _g { MsgPutExtensionsHas0x12::Has0x12 { extensions: _c, .. } => Some(_c), _ => None }, &mut _extensions_fill); cursor.settle(_read) } } else { { let _read = ::sce_forge_runtime::codec::decode_chain_in(&mut _out.extensions_has_0x12, |_c| MsgPutExtensionsHas0x12::NotHas0x12 { extensions: Some(_c), payload: Default::default() }, |_g| match _g { MsgPutExtensionsHas0x12::NotHas0x12 { extensions: Some(_c), .. } => Some(_c), _ => None }, &mut _extensions_fill); cursor.settle(_read) } }
            } else {
                if _has_extensions_18 { cursor.fail(CodecError::PresentIfMismatch) } else { _out.extensions_has_0x12 = MsgPutExtensionsHas0x12::NotHas0x12 { extensions: None, payload: Default::default() } }
                (true, false)
            };
            _has_extensions_18 = _found_extensions[0];
            if _extensions_settled || cursor.failed() {
                if _extensions_full {
                    cursor.note_capacity();
                }
                break;
            }
            if !_extensions_first {
                // Read again into the arm its kinds name, the chain holds them
                // all unless it had no room for one of each: the value cannot
                // hold the arm the frame names.
                if _extensions_full {
                    cursor.fail(CodecError::CapacityExceeded);
                    break;
                }
                cursor.fail(CodecError::PresentIfMismatch);
                break;
            }
            _extensions_first = false;
            cursor.rewind(_extensions_at);
        }
        let payload_len = if !_has_extensions_18 {
            let _v = cursor.read_vle_u64_inline();
            Some(_v)
        } else {
            None
        };
        let payload = if let Some(_len) = payload_len {
            if _len > 4294967295 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = cursor.settle(usize::try_from(_len).map_err(|_| CodecError::NeedMoreBytes));
            Some(cursor.take_slice(_n))
        } else {
            None
        };
        let payload = cursor.settle(payload.map(|_v| ::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(_v)).ok_or(CodecError::LengthOutOfRange)).transpose());
        let payload = cursor.hold(payload.map(|_v| _v.store::<S, MsgPutPayloadField>()).transpose());
        let slice_count = if _has_extensions_18 {
            let _v = cursor.read_vle_u32_inline();
            Some(_v)
        } else {
            None
        };
        if let MsgPutExtensionsHas0x12::Has0x12 { slices: _p, .. } = &mut _out.extensions_has_0x12 {
            if let Some(_n) = slice_count {
            cursor.hold_with(|cursor| _p.refill(|_vec| {
                let mut _full = false;
                for _ in 0.._n {
                    if cursor.failed() { break; }
                    let _entry = ZbufSliceOwned::<S>::read_inline(cursor);
                    ::sce_forge_runtime::codec::push_keeping::<_, ::sce_forge_runtime::codec::NoKinds>(_vec, _entry, &mut _full);
                }
                if _full {
                    return Err(CodecError::CapacityExceeded);
                }
                Ok(())
            }));
        } else {
            cursor.fail(CodecError::PresentIfMismatch);
        }
        }
        _out.header = header;
        if let MsgPutExtensionsHas0x12::NotHas0x12 { payload: _p_payload, .. } = &mut _out.extensions_has_0x12 {
            *_p_payload = payload.unwrap_or_default();
        }
        _out.payload_len = payload_len.into();
        _out.slice_count = slice_count.into();

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: MsgPutFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read_into_inline`] of a value of its own: a list's entry, which the
    /// list then holds.
    #[inline(always)]
    pub fn read_inline<'f>(cursor: &mut SceReader<'f>) -> Self where S: MsgPutFrom<'f> {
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

    pub fn e(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn set_e(&mut self, v: bool) {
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
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: MsgPutWrite {
        MsgPutWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: MsgPutWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The fields `extensions.has(0x12)` decide (docs/adr/0065 §6 R4b, R4c): a value holds the
/// ones of one arm, and `MsgPut` derives the gates from which.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MsgPutExtensionsHas0x12<Extensions, Slices, Payload> {
    /// While `extensions.has(0x12)` holds.
    Has0x12 {
        /// The `extensions` field.
        extensions: ::sce_forge_runtime::codec::Placed<Extensions, MsgPutExtensionsHas0x12Key, { usize::MAX }>,
        /// The `slices` field.
        slices: Slices,
    },
    /// While `extensions.has(0x12)` does not hold.
    NotHas0x12 {
        /// The `extensions` field.
        extensions: Option<::sce_forge_runtime::codec::Chain<Extensions, (), (MsgPutExtensionsHas0x12Key,), { usize::MAX }, 1>>,
        /// The `payload` field.
        payload: Payload,
    },
}

impl<Extensions: Default, Slices: Default, Payload: Default> Default for MsgPutExtensionsHas0x12<Extensions, Slices, Payload> {
    /// The arm held while `extensions.has(0x12)` does not hold, each field at its type's default.
    fn default() -> Self {
        Self::NotHas0x12 { extensions: Default::default(), payload: Default::default(), }
    }
}

/// The kind of entry `extensions.has(0x12)` names: an entry whose identifier is
/// 0x12, which is all of its value (docs/adr/0065 §6 R6a).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MsgPutExtensionsHas0x12Key;

impl<E: super::ext_entry::ExtEntryForm> ::sce_forge_runtime::codec::Key<E> for MsgPutExtensionsHas0x12Key {
    fn matches(entry: &E) -> bool {
        (u64::from(super::ext_entry::ExtEntryEnvelopeForm::header(entry)) & 0x7F) == 18u64
    }
}

impl ::sce_forge_runtime::codec::NotedKey for MsgPutExtensionsHas0x12Key {
    const AT: usize = 0;
}

#[allow(dead_code)]
impl MsgPutExtensionsHas0x12Key {
    /// The entry of the kind: its identifier, and nothing else to say.
    pub fn named() -> super::ext_entry::ExtEntry<'static> {
        super::ext_entry::ExtEntry { header: 0x12, body: super::ext_entry::ExtEntryVariant::CodecZenohExtUnit(Default::default()) }
    }
}

// ── Source (docs/adr/0232) ───────────────────────────────────────────
/// What a value of `MsgPut` says: its presented fields.
/// The codec's writer reads each accessor once where the value lies and
/// builds no parts (docs/adr/0232). A consumer's type implements it, as
/// the codec's own value, view and parts do. A length, a count or the
/// flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait MsgPutSource {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `timestamp` field.
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm>;
    /// The `encoding` field.
    fn encoding(&self) -> Option<&impl super::encoding::EncodingForm>;
    /// The fields `extensions.has(0x12)` decides, held together (docs/adr/0065 §6 R4).
    fn extensions_has_0x12(&self) -> MsgPutExtensionsHas0x12<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295>>;

    /// Write the value into `w` by the codec's printed body, which reads
    /// each accessor where the value lies. A parent writes a value it
    /// holds through this, whatever type holds it.
    #[doc(hidden)]
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        MsgPutWire::write_printed(self, w)
    }
}

#[doc(hidden)]
pub use self::MsgPutSource as MsgPutForm;

impl<T: MsgPutForm + ?Sized> MsgPutForm for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        (**self).timestamp()
    }
    fn encoding(&self) -> Option<&impl super::encoding::EncodingForm> {
        (**self).encoding()
    }
    fn extensions_has_0x12(&self) -> MsgPutExtensionsHas0x12<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295>> {
        (**self).extensions_has_0x12()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

/// The group `MsgPutExtensionsHas0x12` as `MsgPutParts` holds it.
#[allow(dead_code)]
pub type MsgPutExtensionsHas0x12Parts<'a> = MsgPutExtensionsHas0x12<&'a [super::ext_entry::ExtEntryParts<'a>], ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::zbuf_slice::ZbufSliceParts<'a>>, 4294967295>, ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'a>, 4294967295>>;

/// A value of `MsgPut` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. It is one form of the value, written
/// by the codec's source trait as a consumer's own value is
/// (docs/adr/0232).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct MsgPutParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `timestamp` field.
    pub timestamp: ::sce_forge_runtime::codec::Maybe<super::timestamp::TimestampParts<'a>>,
    /// The `encoding` field.
    pub encoding: ::sce_forge_runtime::codec::Maybe<super::encoding::EncodingParts<'a>>,
    /// The fields `extensions.has(0x12)` decides, held together (docs/adr/0065 §6 R4).
    pub extensions_has_0x12: MsgPutExtensionsHas0x12Parts<'a>,
}

impl<'a> MsgPutForm for MsgPutParts<'a> {
    fn extensions_has_0x12(&self) -> MsgPutExtensionsHas0x12<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295>> {
        match &self.extensions_has_0x12 {
            MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => MsgPutExtensionsHas0x12::Has0x12 { extensions: extensions.iter(), slices: slices.iter() },
            MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => MsgPutExtensionsHas0x12::NotHas0x12 { extensions: extensions.as_ref().map(|_e| _e.iter()), payload: *payload },
        }
    }
    fn header(&self) -> u8 {
        self.header
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        self.timestamp.as_option()
    }
    fn encoding(&self) -> Option<&impl super::encoding::EncodingForm> {
        self.encoding.as_option()
    }
}

#[allow(dead_code)]
impl<'a> MsgPutParts<'a> {
    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        MsgPutWire::encode_form(self, w)
    }
}

impl<S: MsgPutWrite> MsgPutForm for MsgPutOwned<S> {
    fn extensions_has_0x12(&self) -> MsgPutExtensionsHas0x12<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295>> {
        match &self.extensions_has_0x12 {
            MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => MsgPutExtensionsHas0x12::Has0x12 { extensions: extensions.list_iter(), slices: slices.list_iter() },
            MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => MsgPutExtensionsHas0x12::NotHas0x12 { extensions: extensions.as_ref().map(|_e| _e.list_iter()), payload: payload.as_bytes() },
        }
    }
    fn header(&self) -> u8 {
        self.header
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        self.timestamp.as_option()
    }
    fn encoding(&self) -> Option<&impl super::encoding::EncodingForm> {
        self.encoding.as_option()
    }
}

impl<'a> MsgPutForm for MsgPutView<'a> {
    fn extensions_has_0x12(&self) -> MsgPutExtensionsHas0x12<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 4294967295>> {
        match &self.extensions_has_0x12 {
            MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => MsgPutExtensionsHas0x12::Has0x12 { extensions: extensions.iter(), slices: slices.iter() },
            MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => MsgPutExtensionsHas0x12::NotHas0x12 { extensions: extensions.as_ref().map(|_e| _e.iter()), payload: *payload },
        }
    }
    fn header(&self) -> u8 {
        self.header
    }
    fn timestamp(&self) -> Option<&impl super::timestamp::TimestampForm> {
        self.timestamp.as_option()
    }
    fn encoding(&self) -> Option<&impl super::encoding::EncodingForm> {
        self.encoding.as_option()
    }
}

/// The codec `MsgPut` itself: what writes a form of its value (its value,
/// its view or its parts, [`MsgPutParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MsgPutWire;

#[allow(dead_code)]
impl MsgPutWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `MsgPut::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: MsgPutForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    #[inline(never)]
    pub fn write_printed<S: MsgPutForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        let (_m_extensions, _m_slices, _m_payload) = match src.extensions_has_0x12() {
            MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => (Some(extensions.slots()), Some(slices), None),
            MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => (extensions.map(|_e| _e.slots()), None, Some(payload)),
        };
        let _k_extensions: usize = _m_extensions.clone().map_or(0, |_l| _l.len());
        let _k_slices: usize = _m_slices.clone().map_or(0, |_l| _l.len());
        let _p_header_t_0: bool = src.timestamp().is_some();
        let _p_header_e_0: bool = src.encoding().is_some();
        let _p_header_z_0: bool = _m_extensions.clone().is_some();
        let _n_d_payload_len_0: usize = match _m_payload {
            Some(_v) => _v.len(),
            None => 0,
        };
        let _f_d_payload_len: Option<usize> = if _m_payload.is_some() { Some(_n_d_payload_len_0) } else { None };
        let _d_payload_len: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_payload_len.unwrap_or(0));
        let _f_d_slice_count: Option<usize> = if _m_slices.clone().is_some() { Some(_k_slices) } else { None };
        let _d_slice_count: u32 = _f_d_slice_count.unwrap_or(0) as u32;
        let _c_header: u8 = (((((src.header() & !0x20) | (u8::from(_p_header_t_0) << 5)) & !0x40) | (u8::from(_p_header_e_0) << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        w.write_u8(_c_header)?;
        if let Some(_v) = src.timestamp() {
            super::timestamp::TimestampForm::write_form(_v, w)?;
        }
        if let Some(_v) = src.encoding() {
            super::encoding::EncodingForm::write_form(_v, w)?;
        }
        if let Some(_v) = _m_extensions.clone() {
            for (_i, _s) in _v.enumerate() {
                match _s {
                    ::sce_forge_runtime::codec::Slot::Entry(_e) => {
                        super::ext_entry::ExtEntryForm::write_form_in(&_e, w, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions))?;
                    }
                    ::sce_forge_runtime::codec::Slot::Named => {
                        super::ext_entry::ExtEntryForm::write_form_in(&MsgPutExtensionsHas0x12Key::named(), w, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions))?;
                    }
                }
            }
        }
        if !matches!(src.extensions_has_0x12(), MsgPutExtensionsHas0x12::Has0x12 { .. }) {
            w.write_vle_u64(_d_payload_len)?;
        }
        if let Some(_v) = _m_payload {
            _v.write_to(w)?;
        }
        if matches!(src.extensions_has_0x12(), MsgPutExtensionsHas0x12::Has0x12 { .. }) {
            w.write_vle_u32(_d_slice_count)?;
        }
        if let Some(_v) = _m_slices.clone() {
            for _e in _v {
                super::zbuf_slice::ZbufSliceForm::write_form(&_e, w)?;
            }
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of<S: MsgPutForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        let (_m_extensions, _m_slices, _m_payload) = match src.extensions_has_0x12() {
            MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => (Some(extensions.slots()), Some(slices), None),
            MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => (extensions.map(|_e| _e.slots()), None, Some(payload)),
        };
        let _k_extensions: usize = _m_extensions.clone().map_or(0, |_l| _l.len());
        let _k_slices: usize = _m_slices.clone().map_or(0, |_l| _l.len());
        let _p_header_t_0: bool = src.timestamp().is_some();
        let _p_header_e_0: bool = src.encoding().is_some();
        let _p_header_z_0: bool = _m_extensions.clone().is_some();
        let _n_d_payload_len_0: usize = match _m_payload {
            Some(_v) => _v.len(),
            None => 0,
        };
        let _f_d_payload_len: Option<usize> = if _m_payload.is_some() { Some(_n_d_payload_len_0) } else { None };
        let _d_payload_len: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_payload_len.unwrap_or(0));
        let _f_d_slice_count: Option<usize> = if _m_slices.clone().is_some() { Some(_k_slices) } else { None };
        let _d_slice_count: u32 = _f_d_slice_count.unwrap_or(0) as u32;
        let _c_header: u8 = (((((src.header() & !0x20) | (u8::from(_p_header_t_0) << 5)) & !0x40) | (u8::from(_p_header_e_0) << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.timestamp() {
            _n += super::timestamp::TimestampWire::size_of(_v);
        }
        if let Some(_v) = src.encoding() {
            _n += super::encoding::EncodingWire::size_of(_v);
        }
        if let Some(_v) = _m_extensions.clone() {
            for (_i, _s) in _v.enumerate() {
                match _s {
                    ::sce_forge_runtime::codec::Slot::Entry(_e) => {
                        _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
                    }
                    ::sce_forge_runtime::codec::Slot::Named => {
                        _n += super::ext_entry::ExtEntryWire::size_of_in(&MsgPutExtensionsHas0x12Key::named(), &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
                    }
                }
            }
        }
        if !matches!(src.extensions_has_0x12(), MsgPutExtensionsHas0x12::Has0x12 { .. }) {
            _n += ::sce_forge_runtime::codec::vle_width(_d_payload_len, 64);
        }
        if let Some(_v) = _m_payload {
            _n += _v.len();
        }
        if matches!(src.extensions_has_0x12(), MsgPutExtensionsHas0x12::Has0x12 { .. }) {
            _n += ::sce_forge_runtime::codec::vle_width(u64::from(_d_slice_count), 32);
        }
        if let Some(_v) = _m_slices.clone() {
            for _e in _v {
                _n += super::zbuf_slice::ZbufSliceWire::size_of(&_e);
            }
        }
        _n
    }
}

impl<S: MsgPutForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for MsgPutWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as MsgPutForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl MsgPutWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: MsgPutForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: MsgPutForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as MsgPutForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


/// The admission set `pico` of the document (docs/adr/0199, D1): an
/// unknown mandatory entry refused, the reserved value refused, the
/// bytes a known body leaves unread read past.
pub static ADMISSION_PICO: ::sce_forge_runtime::codec::AdmissionSet = ::sce_forge_runtime::codec::AdmissionSet {
    refuse_unknown_mandatory: true,
    refuse_unknown: false,
    reserved: ::sce_forge_runtime::codec::ReservedRule::Refuse,
    refuse_unread_body: false,
    bodies: &[],
};

/// The admission set `strict` of the document (docs/adr/0199, D1): an
/// unknown mandatory entry refused, the reserved value refused, the
/// bytes a known body leaves unread refused.
pub static ADMISSION_STRICT: ::sce_forge_runtime::codec::AdmissionSet = ::sce_forge_runtime::codec::AdmissionSet {
    refuse_unknown_mandatory: true,
    refuse_unknown: false,
    reserved: ::sce_forge_runtime::codec::ReservedRule::Refuse,
    refuse_unread_body: true,
    bodies: &[],
};


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `MsgPutView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait MsgPutHook<'f>: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::shared_bodies::SetBodiesHook<'f> + super::timestamp::TimestampHook<'f> + super::encoding::EncodingHook<'f> + super::ext_entry::ExtEntryHook<'f> + super::zbuf_slice::ZbufSliceHook<'f> {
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
        if let Some(shown) = <Self as super::timestamp::TimestampHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::encoding::EncodingHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::ext_entry::ExtEntryHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::zbuf_slice::ZbufSliceHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        None
    }

    /// Read the body of the entry of the chain `entry_of.0` whose identifier
    /// carrier is `entry_of.1`, which the view's table admitted by `admit` with
    /// the rank `rank` and which occupies `entry`, by the bodies of its set, and
    /// show its view to the hook where it looks at it (docs/adr/0225, D7,
    /// amendments of 2026-12-20 and fifth amendment); a body refused is
    /// recorded in `reader`. `false` where the read reaches no body of the chain.
    #[doc(hidden)]
    fn read_table_body(
        &mut self,
        reader: &mut ::sce_forge_runtime::codec::SceReader<'f>,
        admit: &::sce_forge_runtime::codec::ChainAdmit,
        entry_of: (::sce_forge_runtime::codec::ChainSite, u64),
        rank: Option<u32>,
        entry: &'f [u8],
    ) -> bool {
        <Self as super::timestamp::TimestampHook<'f>>::read_table_body(self, reader, admit, entry_of, rank, entry)
            || <Self as super::encoding::EncodingHook<'f>>::read_table_body(self, reader, admit, entry_of, rank, entry)
            || <Self as super::ext_entry::ExtEntryHook<'f>>::read_table_body(self, reader, admit, entry_of, rank, entry)
            || <Self as super::zbuf_slice::ZbufSliceHook<'f>>::read_table_body(self, reader, admit, entry_of, rank, entry)
    }
}

impl<'f, H: ?Sized> MsgPutHook<'f> for H where H: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::shared_bodies::SetBodiesHook<'f> + super::timestamp::TimestampHook<'f> + super::encoding::EncodingHook<'f> + super::ext_entry::ExtEntryHook<'f> + super::zbuf_slice::ZbufSliceHook<'f> {}

/// A `MsgPutHook` as the hook the table of `MsgPutView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it.
#[allow(dead_code)]
pub struct MsgPutTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + MsgPutHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for MsgPutTableHook<'_, H> {
    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as MsgPutHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn read_body(
        &mut self,
        reader: &mut ::sce_forge_runtime::codec::SceReader<'f>,
        admit: &::sce_forge_runtime::codec::ChainAdmit,
        entry_of: (::sce_forge_runtime::codec::ChainSite, u64),
        rank: Option<u32>,
        entry: &'f [u8],
    ) {
        <H as MsgPutHook<'f>>::read_table_body(self.0, reader, admit, entry_of, rank, entry);
    }
}

/// How a list of `MsgPut` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct MsgPutWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for MsgPutWalk {
    type Entry<'b> = MsgPutView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        MsgPutView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: MsgPutHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for MsgPutWalk {
    #[inline(always)]
    fn read_into_with(_r: &mut SceReader<'f>, _out: &mut Self::Entry<'f>, _a: &[u8; 0], _h: &mut H) {
        MsgPutView::read_into_with(_r, _out, _h);
    }

    #[inline(always)]
    fn read_into_in_place(_r: &mut SceReader<'f>, _out: &mut Self::Entry<'f>, _a: &[u8; 0], _h: &mut H) {
        MsgPutView::read_into_with_inline(_r, _out, _h);
    }
}

/// How a chain of `MsgPut` whose loop a body on the build's hot path holds in
/// place reads its entries (docs/adr/0140; docs/adr/0225, D7): each by its form held
/// in place, where the walk of its lists, which every other scan reads by, reads each
/// by its entry point. No list names it as its type.
#[allow(dead_code)]
pub(super) struct MsgPutHeldWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for MsgPutHeldWalk {
    type Entry<'b> = MsgPutView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        MsgPutView::read_with_inline(_r, &mut ())
    }

    #[inline(always)]
    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {
        <MsgPutWalk as ::sce_forge_runtime::codec::ListWalk<0>>::advance(_e, _s)
    }
}

impl<'f, H: MsgPutHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for MsgPutHeldWalk {
    #[inline(always)]
    fn read_into_with(_r: &mut SceReader<'f>, _out: &mut Self::Entry<'f>, _a: &[u8; 0], _h: &mut H) {
        MsgPutView::read_into_with_inline(_r, _out, _h);
    }
}

/// The number each carrier of `MsgPut` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for MsgPutView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.header),
            _ => 0,
        }
    }
}
// `MsgPutView` is what a decode of `MsgPut` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `MsgPut` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `MsgPut::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
/// The site the entries of the chain `extensions` are shown to a hook at
/// (docs/adr/0130), a number of its set, which a hook that tells its chains
/// apart names rather than spells (docs/adr/0199, D6; docs/adr/0225, D7,
/// sixteenth amendment).
pub const MSG_PUT_EXTENSIONS_SITE: ::sce_forge_runtime::codec::ChainSite = ::sce_forge_runtime::codec::ChainSite::new(0x9c08ea80);

/// How `extensions` reads its entries: the walk of every list of `ExtEntryView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type MsgPutExtensionsWalk = super::ext_entry::ExtEntryWalk;

/// The bodies of the chain `extensions`: those of its set, in a build whose set
/// reads every body the view keeps as its view (docs/adr/0180, D6, amendment of
/// 2026-12-25), so the chain is walked by the walk of every chain of the set.
#[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
#[allow(dead_code)]
pub type MsgPutExtensionsBodies = super::shared_bodies::SetBodies;

/// Where the view keeps those bodies: the places of its set, in such a build.
#[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
#[allow(dead_code)]
pub type MsgPutExtensionsBodiesKept<'n, 'f> = super::shared_bodies::SetBodiesKept<'n, 'f>;

/// The bodies of the chain `extensions` in a build whose set names no codec of
/// some body the view keeps: the bodies it keeps read by their codecs here, and
/// every other as its set reads it.
#[cfg(not(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response")))]
#[allow(dead_code)]
pub enum MsgPutExtensionsBodies {}

/// Where the view keeps those bodies, in such a build.
#[cfg(not(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response")))]
#[allow(dead_code)]
pub enum MsgPutExtensionsBodiesKept<'n, 'f: 'n> {
    /// A body read by `source_info_ext`.
    SourceInfoExt(&'n mut ::sce_forge_runtime::codec::Maybe<<super::source_info_ext::SourceInfoExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>),
}

#[cfg(not(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response")))]
impl<'n, 'f: 'n> ::sce_forge_runtime::codec::KeptPlace for MsgPutExtensionsBodiesKept<'n, 'f> {
    fn leave_none(&mut self) {
        match self {
            Self::SourceInfoExt(at) => **at = ::sce_forge_runtime::codec::Maybe::none(),
        }
    }
}

#[cfg(not(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response")))]
impl ::sce_forge_runtime::codec::ChainBodies for MsgPutExtensionsBodies {
    const CODECS: &'static [&'static str] = <super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodies>::CODECS;
    const NUMBERS: &'static [u8] = <super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodies>::NUMBERS;
    const CHOSEN_BY_SETS: bool = <super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodies>::CHOSEN_BY_SETS;

    type Keeps<'n, 'f: 'n> = ::sce_forge_runtime::codec::KeptBodies<'n, MsgPutExtensionsBodiesKept<'n, 'f>>;

    #[inline(always)]
    fn judge<'n, 'f: 'n>(
        number: u8,
        reader: &mut ::sce_forge_runtime::codec::SceReader<'f>,
        place: Option<&mut ::sce_forge_runtime::codec::KeptPlaceOf<'n, 'f, Self>>,
    ) -> bool {
        const KEPT_0: u8 = ::sce_forge_runtime::codec::codec_number(<super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodies>::CODECS, "source_info_ext");
        match number {
            KEPT_0 => ::sce_forge_runtime::codec::judge_body_in_place::<super::source_info_ext::SourceInfoExtWalk>(
                reader,
                match place {
                    Some(MsgPutExtensionsBodiesKept::SourceInfoExt(at)) => Some(&mut **at),
                    _ => None,
                },
                |reader, view| <<super::source_info_ext::SourceInfoExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>::read_into_with(reader, view, &mut ()),
            ),
            _ => <super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodies>::judge(number, reader, None),
        }
    }
}

#[cfg(not(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response")))]
impl<'f, H: ?Sized + super::shared_bodies::SetBodiesHook<'f>> ::sce_forge_runtime::codec::ChainBodiesShown<'f, H> for MsgPutExtensionsBodies {
    const SHOWN: bool = <super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodiesShown<'f, H>>::SHOWN;

    #[inline(always)]
    fn read<'n>(
        reader: &mut ::sce_forge_runtime::codec::SceReader<'f>,
        hook: &mut H,
        entry_of: (::sce_forge_runtime::codec::ChainSite, u64),
        number: u8,
        body: &'f [u8],
        refuse_unread: bool,
        place: Option<&mut ::sce_forge_runtime::codec::KeptPlaceOf<'n, 'f, Self>>,
    ) -> Result<(), ::sce_forge_runtime::codec::RefusedFor>
    where
        'f: 'n,
    {
        const KEPT_0: u8 = ::sce_forge_runtime::codec::codec_number(<super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodies>::CODECS, "source_info_ext");
        match number {
            KEPT_0 => ::sce_forge_runtime::codec::read_known_body::<super::source_info_ext::SourceInfoExtWalk>(body, refuse_unread)
                .map(|view| {
                    #[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
                    ::sce_forge_runtime::codec::show_body(reader, hook, entry_of, &view, body);
                    if let Some(MsgPutExtensionsBodiesKept::SourceInfoExt(at)) = place {
                        at.set(view);
                    }
                }),
            _ => <super::shared_bodies::SetBodies as ::sce_forge_runtime::codec::ChainBodiesShown<'f, H>>::read(
                reader,
                hook,
                entry_of,
                number,
                body,
                refuse_unread,
                None,
            ),
        }
    }
}


/// The rule of the site of the chain `extensions` (docs/adr/0225, D7): the site
/// its entries are shown to a hook at, and the places of its scan, of what
/// it admits and of the slot and the kind its view keeps and notes the
/// entry of each rank by, which the view's read hands the walk of its hook.
const MSG_PUT_EXTENSIONS_SITE_RULE: ::sce_forge_runtime::codec::ChainSiteRule<::sce_forge_runtime::codec::AdmitsReading<super::shared_bodies::SetChains, MsgPutExtensionsBodies>> = ::sce_forge_runtime::codec::ChainSiteRule::new(MSG_PUT_EXTENSIONS_SITE, super::shared_bodies::SetChains::SCAN_E66935398A102169, ::sce_forge_runtime::codec::AdmitsReading::new(super::shared_bodies::SetChains::ADMIT_6E70C7A5983F78A0).placing(super::shared_bodies::SetChains::PLACES_F7E0AFC102D453A1, super::shared_bodies::SetChains::PLACES_8A61D116E100AEA0));

/// How `slices` reads its entries: the walk of every list of `ZbufSliceView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type MsgPutSlicesWalk = super::zbuf_slice::ZbufSliceWalk;

/// The group `MsgPutExtensionsHas0x12` as `MsgPutView` holds it.
#[allow(dead_code)]
pub type MsgPutExtensionsHas0x12View<'a> = MsgPutExtensionsHas0x12<::sce_forge_runtime::codec::Without<ListView<'a, super::ext_entry::ExtEntryWalk, 0>>, Bounded<ListView<'a, super::zbuf_slice::ZbufSliceWalk, 0>, 4294967295>, ::sce_forge_runtime::codec::Bytes<'a, 4294967295>>;

#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct MsgPutView<'a> {
    pub header: u8,
    pub timestamp: ::sce_forge_runtime::codec::Maybe<TimestampView<'a>>,
    pub encoding: ::sce_forge_runtime::codec::Maybe<EncodingView<'a>>,
    pub extensions_has_0x12: MsgPutExtensionsHas0x12View<'a>,
    pub payload_len: ::sce_forge_runtime::codec::Maybe<u64>,
    pub slice_count: ::sce_forge_runtime::codec::Maybe<u32>,
    pub source_info: ::sce_forge_runtime::codec::Maybe<super::source_info_ext::SourceInfoExtView<'a>>,
    pub attachment: ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>,
}

impl<'a> Default for MsgPutView<'a> {
    fn default() -> Self {
        Self {
            header: 0x01u8,
            timestamp: Default::default(),
            encoding: Default::default(),
            extensions_has_0x12: Default::default(),
            payload_len: Default::default(),
            slice_count: Default::default(),
            source_info: Default::default(),
            attachment: Default::default(),
        }
    }
}
#[allow(dead_code)]
impl<'a> MsgPutView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`MsgPutIn::decode`], held as a view. On success the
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
    pub fn read_with<H: MsgPutHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        let mut _out = Self::default();
        Self::read_into_with(cursor, &mut _out, _hook);
        _out
    }

    /// [`Self::read_with`] held in place where it is called: the view's default
    /// read into by [`Self::read_into_with_inline`], the one body of the form
    /// held in place of a view that holds a body (docs/adr/0227, D4 as amended
    /// 2026-12-26), so no second copy of it is printed here.
    #[inline(always)]
    pub fn read_with_inline<H: MsgPutHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        let mut _out = Self::default();
        Self::read_into_with_inline(cursor, &mut _out, _hook);
        _out
    }

    /// [`Self::read_into_with`] with `()` for the hook, which is shown
    /// nothing.
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self) {
        Self::read_into_with(cursor, _out, &mut ());
    }

    /// [`Self::read_with`] into `_out`, the place the caller names
    /// (docs/adr/0227): each field is written there once and each body the
    /// view holds, an arm of its variant or an embedded body, is read where it
    /// stands in `_out`. A body whose view is read by its value read is
    /// stored there by that read, an arm made of it once whatever `_out` held
    /// and a gated body made present holding it, with no default of it made
    /// first (docs/adr/0227, amendment of 2026-12-18). Any other is read in
    /// place where `_out` holds that arm or a present body already, as a
    /// destination read into frame after frame does, and is otherwise first
    /// made holding its body's default. So each body is read by one call, and
    /// this is the one body of the view (docs/adr/0227, amendment of
    /// 2026-12-13).
    /// Each entry the view keeps of a chain is kept by the walk in its field
    /// of `_out`, made none first (docs/adr/0227, amendment of 2026-12-22).
    /// On a refusal `_out` holds what the reads made of the frame and is not
    /// to be read.
    #[inline(never)]
    pub fn read_into_with<H: MsgPutHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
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
        if (header & 0x40u8) != 0 {
            EncodingView::read_into_with(cursor, _out.encoding.get_or_insert_with(EncodingView::default), _hook);
        } else {
            _out.encoding = Default::default();
        }
        _out.source_info = ::sce_forge_runtime::codec::Maybe::none();
        _out.attachment = ::sce_forge_runtime::codec::Maybe::none();
        let mut _slots_extensions: [&mut ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>; 1] = [&mut _out.attachment];
        let mut _bodies_extensions = [(0x41, MsgPutExtensionsBodiesKept::SourceInfoExt(&mut _out.source_info))];
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        let mut _notes_extensions = ::sce_forge_runtime::codec::ChainNotes::<1>::new();
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let mut _noted_kinds = [None::<usize>; 1];
            let mut _keep: ::sce_forge_runtime::codec::Kept<'_, super::ext_entry::ExtEntryView<'_>, 0, _, _, _> = ::sce_forge_runtime::codec::Kept::new([]).keeping(&mut _slots_extensions).keeping_bodies(::sce_forge_runtime::codec::KeptBodies::new(&mut _bodies_extensions)).noting(&mut _noted_kinds);
            let _count = ::sce_forge_runtime::codec::ChainHook::walk::<super::ext_entry::ExtEntryWalk, _, 0>(_hook, cursor, MSG_PUT_EXTENSIONS_SITE_RULE, &mut _keep);
            _notes_extensions = ::sce_forge_runtime::codec::ChainNotes::scanned(_count, _noted_kinds);
            extensions = cursor.require(Bounded::new(ListView::new(_rest, _count, [])), CodecError::TooManyElements);
        } else {
            extensions = None;
        }
        let _has_extensions_18 = _notes_extensions.has(0);
        let payload_len = if !_has_extensions_18 {
            let _v = cursor.read_vle_u64();
            Some(_v)
        } else {
            None
        };
        let payload = if let Some(_len) = payload_len {
            if _len > 4294967295 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = cursor.settle(usize::try_from(_len).map_err(|_| CodecError::NeedMoreBytes));
            Some(cursor.take_slice(_n))
        } else {
            None
        };
        let payload = cursor.settle(payload.map(|_v| ::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(_v)).ok_or(CodecError::LengthOutOfRange)).transpose());
        let slice_count = if _has_extensions_18 {
            let _v = cursor.read_vle_u32();
            Some(_v)
        } else {
            None
        };
        #[allow(clippy::needless_late_init)]
        let slices: Option<Bounded<ListView<'a, super::zbuf_slice::ZbufSliceWalk, 0>, 4294967295>>;
        if let Some(_n) = slice_count {
            let _rest = cursor.rest();
            let mut _count: u32 = 0;
            for _ in 0.._n {
                if cursor.failed() {
                    break;
                }
                if _count == 4294967295 {
                    cursor.fail(CodecError::TooManyElements);
                }
                ZbufSliceView::read_with(cursor, _hook);
                _count += u32::from(!cursor.failed());
            }
            slices = cursor.require(Bounded::new(ListView::new(_rest, _count, [])), CodecError::TooManyElements);
        } else {
            slices = None;
        }
        if cursor.failed() {
            return;
        }
        _out.header = header;
        _out.extensions_has_0x12 = Option::unwrap_or_default(if _has_extensions_18 { cursor.require(extensions.and_then(|_l| ::sce_forge_runtime::codec::place_noted::<_, MsgPutExtensionsHas0x12Key, { usize::MAX }, 1>(_l.into_inner(), &_notes_extensions).ok()), CodecError::PresentIfMismatch).map(|_m0| MsgPutExtensionsHas0x12::Has0x12 { extensions: _m0, slices: slices.unwrap_or_default() }) } else { Some(MsgPutExtensionsHas0x12::NotHas0x12 { extensions: extensions.and_then(|_l| cursor.require(::sce_forge_runtime::codec::Chain::from_scan(::sce_forge_runtime::codec::Without::whole(_l.into_inner()), &_notes_extensions), CodecError::PresentIfMismatch)), payload: payload.unwrap_or_default() }) });
        _out.payload_len = payload_len.into();
        _out.slice_count = slice_count.into();

    }

    /// [`Self::read_into_with`] held in place where it is called: the same
    /// body, which each site on the build's hot path holds, reading each body
    /// the view holds where it stands in `_out` by its form held in place, and
    /// its ZInts held in place (docs/adr/0140; docs/adr/0227, D4 as amended
    /// 2026-12-26). [`Self::decode_with`] calls the entry point; a consumer
    /// whose own read is on its hot path reads the frame by this one:
    /// `cursor.read_frame(|reader| Self::read_into_with_inline(reader, ..))`.
    #[inline(always)]
    pub fn read_into_with_inline<H: MsgPutHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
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
            TimestampView::read_into_with_inline(cursor, _out.timestamp.get_or_insert_with(TimestampView::default), _hook);
        } else {
            _out.timestamp = Default::default();
        }
        if (header & 0x40u8) != 0 {
            EncodingView::read_into_with_inline(cursor, _out.encoding.get_or_insert_with(EncodingView::default), _hook);
        } else {
            _out.encoding = Default::default();
        }
        _out.source_info = ::sce_forge_runtime::codec::Maybe::none();
        _out.attachment = ::sce_forge_runtime::codec::Maybe::none();
        let mut _slots_extensions: [&mut ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>; 1] = [&mut _out.attachment];
        let mut _bodies_extensions = [(0x41, MsgPutExtensionsBodiesKept::SourceInfoExt(&mut _out.source_info))];
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        let mut _notes_extensions = ::sce_forge_runtime::codec::ChainNotes::<1>::new();
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let mut _noted_kinds = [None::<usize>; 1];
            let mut _keep: ::sce_forge_runtime::codec::Kept<'_, super::ext_entry::ExtEntryView<'_>, 0, _, _, _> = ::sce_forge_runtime::codec::Kept::new([]).keeping(&mut _slots_extensions).keeping_bodies(::sce_forge_runtime::codec::KeptBodies::new(&mut _bodies_extensions)).noting(&mut _noted_kinds);
            let _count = ::sce_forge_runtime::codec::ChainHook::walk::<super::ext_entry::ExtEntryWalk, _, 0>(_hook, cursor, MSG_PUT_EXTENSIONS_SITE_RULE, &mut _keep);
            _notes_extensions = ::sce_forge_runtime::codec::ChainNotes::scanned(_count, _noted_kinds);
            extensions = cursor.require(Bounded::new(ListView::new(_rest, _count, [])), CodecError::TooManyElements);
        } else {
            extensions = None;
        }
        let _has_extensions_18 = _notes_extensions.has(0);
        let payload_len = if !_has_extensions_18 {
            let _v = cursor.read_vle_u64_inline();
            Some(_v)
        } else {
            None
        };
        let payload = if let Some(_len) = payload_len {
            if _len > 4294967295 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = cursor.settle(usize::try_from(_len).map_err(|_| CodecError::NeedMoreBytes));
            Some(cursor.take_slice(_n))
        } else {
            None
        };
        let payload = cursor.settle(payload.map(|_v| ::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(_v)).ok_or(CodecError::LengthOutOfRange)).transpose());
        let slice_count = if _has_extensions_18 {
            let _v = cursor.read_vle_u32_inline();
            Some(_v)
        } else {
            None
        };
        #[allow(clippy::needless_late_init)]
        let slices: Option<Bounded<ListView<'a, super::zbuf_slice::ZbufSliceWalk, 0>, 4294967295>>;
        if let Some(_n) = slice_count {
            let _rest = cursor.rest();
            let mut _count: u32 = 0;
            for _ in 0.._n {
                if cursor.failed() {
                    break;
                }
                if _count == 4294967295 {
                    cursor.fail(CodecError::TooManyElements);
                }
                ZbufSliceView::read_with_inline(cursor, _hook);
                _count += u32::from(!cursor.failed());
            }
            slices = cursor.require(Bounded::new(ListView::new(_rest, _count, [])), CodecError::TooManyElements);
        } else {
            slices = None;
        }
        if cursor.failed() {
            return;
        }
        _out.header = header;
        _out.extensions_has_0x12 = Option::unwrap_or_default(if _has_extensions_18 { cursor.require(extensions.and_then(|_l| ::sce_forge_runtime::codec::place_noted::<_, MsgPutExtensionsHas0x12Key, { usize::MAX }, 1>(_l.into_inner(), &_notes_extensions).ok()), CodecError::PresentIfMismatch).map(|_m0| MsgPutExtensionsHas0x12::Has0x12 { extensions: _m0, slices: slices.unwrap_or_default() }) } else { Some(MsgPutExtensionsHas0x12::NotHas0x12 { extensions: extensions.and_then(|_l| cursor.require(::sce_forge_runtime::codec::Chain::from_scan(::sce_forge_runtime::codec::Without::whole(_l.into_inner()), &_notes_extensions), CodecError::PresentIfMismatch)), payload: payload.unwrap_or_default() }) });
        _out.payload_len = payload_len.into();
        _out.slice_count = slice_count.into();

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: MsgPutHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`MsgPutIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut MsgPutIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: MsgPutLentStorage {
        _out.header = self.header;
        match self.timestamp.as_option() {
            Some(_b) => _b.into_builder(_out.timestamp.insert(Default::default()))?,
            None => _out.timestamp = Default::default(),
        }
        match self.encoding.as_option() {
            Some(_b) => _b.into_builder(_out.encoding.insert(Default::default()))?,
            None => _out.encoding = Default::default(),
        }
        match &self.extensions_has_0x12 {
            MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => {
                let _o_extensions = ::sce_forge_runtime::codec::Placed::new({ let mut _v: <::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField>>::List<ExtEntryOwned<::sce_forge_runtime::codec::Lent<'a, D>>> = ::sce_forge_runtime::codec::SceList::empty(); for _e in ::sce_forge_runtime::codec::Entries::entries(extensions.rest()) { ::sce_forge_runtime::codec::SceList::try_push(&mut _v, Default::default())?; if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(&mut _v) { _e.into_builder(_slot)?; } } _v }, extensions.place()).expect("the projection keeps each entry's identifier");
                let mut _o_slices: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField>>::List<ZbufSliceOwned<::sce_forge_runtime::codec::Lent<'a, D>>>, 4294967295> = Default::default();
                _o_slices.refill(|_vec| {
                    for _e in slices.iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?;
                _out.extensions_has_0x12 = MsgPutExtensionsHas0x12::Has0x12 { extensions: _o_extensions, slices: _o_slices };
            }
            MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => {
                let _o_extensions = match extensions { Some(_l) => Some(::sce_forge_runtime::codec::Chain::new({ let mut _v: <::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField>>::List<ExtEntryOwned<::sce_forge_runtime::codec::Lent<'a, D>>> = ::sce_forge_runtime::codec::SceList::empty(); for _e in ::sce_forge_runtime::codec::Entries::entries(_l.inner()) { ::sce_forge_runtime::codec::SceList::try_push(&mut _v, Default::default())?; if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(&mut _v) { _e.into_builder(_slot)?; } } _v }).expect("the projection keeps each entry's identifier")), None => None };
                let mut _o_payload: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsBytes<MsgPutPayloadField>>::Bytes, 4294967295> = Default::default();
                _o_payload = *payload;
                _out.extensions_has_0x12 = MsgPutExtensionsHas0x12::NotHas0x12 { extensions: _o_extensions, payload: _o_payload };
            }
        }
        _out.payload_len = self.payload_len.clone();
        _out.slice_count = self.slice_count.clone();
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`MsgPutIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        MsgPutWire::encode_form(self, w)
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

    pub fn e(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

// ── Owned projection (storage-parameterised native form) ─────────────
// `MsgPut<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `MsgPutOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `MsgPutOwned<Heap>` holds growable
// containers with the declared capacities advisory, `MsgPutOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `MsgPutOwned` alone is the build's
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
// `let v: MsgPutOwned = MsgPutOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `MsgPut<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> MsgPutIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: MsgPutLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`MsgPutOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: MsgPutFrom<'a>>(self) -> Result<MsgPutOwned<S>, CodecError> {
        Ok(MsgPutOwned {
            header: self.header,
            timestamp: self.timestamp.into_option().map(|_v| _v.try_into_owned_in::<S>()).transpose()?.into(),
            encoding: self.encoding.into_option().map(|_v| _v.try_into_owned_in::<S>()).transpose()?.into(),
            extensions_has_0x12: match self.extensions_has_0x12 { MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => MsgPutExtensionsHas0x12::Has0x12 { extensions: ::sce_forge_runtime::codec::try_collect_held(extensions, |_e| _e.try_into_owned_in::<S>())?, slices: ::sce_forge_runtime::codec::try_collect_bounded(slices, |_e| _e.try_into_owned_in::<S>())? }, MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => MsgPutExtensionsHas0x12::NotHas0x12 { extensions: ::sce_forge_runtime::codec::try_collect_optional(extensions, |_e| _e.try_into_owned_in::<S>())?, payload: payload.store::<S, MsgPutPayloadField>()? }, },
            payload_len: self.payload_len,
            slice_count: self.slice_count,
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: MsgPutStorage> MsgPutOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<MsgPutIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut MsgPutIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        _out.header = self.header;
        match self.timestamp.as_option() {
            Some(_v) => _v.as_borrowed_into(_out.timestamp.insert(Default::default())),
            None => _out.timestamp = Default::default(),
        }
        match self.encoding.as_option() {
            Some(_v) => _v.as_borrowed_into(_out.encoding.insert(Default::default())),
            None => _out.encoding = Default::default(),
        }
        match &self.extensions_has_0x12 {
            MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => {
                let _o_extensions = ::sce_forge_runtime::codec::Placed::new({ let mut _v: <::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField>>::List<ExtEntryOwned<::sce_forge_runtime::codec::Lent<'o, S>>> = ::sce_forge_runtime::codec::SceList::empty(); ::sce_forge_runtime::codec::try_project_bounded_into(&mut _v, extensions.rest(), |_e| Ok(_e.as_borrowed()))?; _v }, extensions.place()).expect("the projection keeps each entry's identifier");
                let mut _o_slices: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsList<MsgPutSlicesField>>::List<ZbufSliceOwned<::sce_forge_runtime::codec::Lent<'o, S>>>, 4294967295> = Default::default();
                _o_slices.refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, slices.inner(), |_e| Ok(_e.as_borrowed())))?;
                _out.extensions_has_0x12 = MsgPutExtensionsHas0x12::Has0x12 { extensions: _o_extensions, slices: _o_slices };
            }
            MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => {
                let _o_extensions = match extensions { Some(_l) => Some(::sce_forge_runtime::codec::Chain::new({ let mut _v: <::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsList<MsgPutExtensionsField>>::List<ExtEntryOwned<::sce_forge_runtime::codec::Lent<'o, S>>> = ::sce_forge_runtime::codec::SceList::empty(); ::sce_forge_runtime::codec::try_project_bounded_into(&mut _v, _l.inner(), |_e| Ok(_e.as_borrowed()))?; _v }).expect("the projection keeps each entry's identifier")), None => None };
                let mut _o_payload: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsBytes<MsgPutPayloadField>>::Bytes, 4294967295> = Default::default();
                _o_payload = payload.as_bytes();
                _out.extensions_has_0x12 = MsgPutExtensionsHas0x12::NotHas0x12 { extensions: _o_extensions, payload: _o_payload };
            }
        }
        _out.payload_len = self.payload_len.clone();
        _out.slice_count = self.slice_count.clone();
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
    pub fn transcode_in<D: for<'x> MsgPutFrom<'x>>(&self) -> Result<MsgPutOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `MsgPut` asks of a storage profile
/// beside MsgPutStorage: that it is an origin profile, and
/// that each byte string and text of `MsgPut` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait MsgPutOrigin: MsgPutStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<MsgPutPayloadField> + super::timestamp::TimestampOrigin + super::encoding::EncodingOrigin + super::ext_entry::ExtEntryOrigin + super::zbuf_slice::ZbufSliceOrigin {}

impl<S: MsgPutStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<MsgPutPayloadField> + super::timestamp::TimestampOrigin + super::encoding::EncodingOrigin + super::ext_entry::ExtEntryOrigin + super::zbuf_slice::ZbufSliceOrigin> MsgPutOrigin for S {}

#[allow(dead_code)]
impl<'a, D> MsgPutIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: MsgPutLentStorage {
    /// Project this borrowed view into an owned [`MsgPutOwned`]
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
    pub fn try_into_owned_in_origin<S: MsgPutOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<MsgPutOwned<S>, CodecError> {
        Ok(MsgPutOwned {
            header: self.header,
            timestamp: self.timestamp.into_option().map(|_v| _v.try_into_owned_in_origin::<S>(origin)).transpose()?.into(),
            encoding: self.encoding.into_option().map(|_v| _v.try_into_owned_in_origin::<S>(origin)).transpose()?.into(),
            extensions_has_0x12: match self.extensions_has_0x12 { MsgPutExtensionsHas0x12::Has0x12 { extensions, slices } => MsgPutExtensionsHas0x12::Has0x12 { extensions: ::sce_forge_runtime::codec::try_collect_held(extensions, |_e| _e.try_into_owned_in_origin::<S>(origin))?, slices: ::sce_forge_runtime::codec::try_collect_bounded(slices, |_e| _e.try_into_owned_in_origin::<S>(origin))? }, MsgPutExtensionsHas0x12::NotHas0x12 { extensions, payload } => MsgPutExtensionsHas0x12::NotHas0x12 { extensions: ::sce_forge_runtime::codec::try_collect_optional(extensions, |_e| _e.try_into_owned_in_origin::<S>(origin))?, payload: ::sce_forge_runtime::codec::Bounded::from_built(<S as ::sce_forge_runtime::codec::OriginBytes<MsgPutPayloadField>>::bytes_from(origin, payload.into_inner().as_slice()))? }, },
            payload_len: self.payload_len,
            slice_count: self.slice_count,
        })
    }
}