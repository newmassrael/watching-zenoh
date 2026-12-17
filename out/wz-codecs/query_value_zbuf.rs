// SCE-MAP: query_value_zbuf:57 :: _forge_body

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
use super::encoding::EncodingView;
use super::query_value::QueryValueView;
use super::zbuf_slice::ZbufSliceView;

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::encoding::EncodingOwned;
use super::query_value::QueryValueOwned;
use super::zbuf_slice::ZbufSliceOwned;
/// The field `slices` of `QueryValueZbuf`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct QueryValueZbufSlicesField;

impl ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField> for ::sce_forge_runtime::codec::Inline {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 4294967295, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}


/// What `QueryValueZbufIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait QueryValueZbufStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField> + super::encoding::EncodingStorage + super::query_value::QueryValueStorage + super::zbuf_slice::ZbufSliceStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField> + super::encoding::EncodingStorage + super::query_value::QueryValueStorage + super::zbuf_slice::ZbufSliceStorage> QueryValueZbufStorage for S {}

/// What `QueryValueZbufIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `QueryValueZbuf` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait QueryValueZbufLentStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField> + super::encoding::EncodingLentStorage + super::query_value::QueryValueLentStorage + super::zbuf_slice::ZbufSliceLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField> + super::encoding::EncodingLentStorage + super::query_value::QueryValueLentStorage + super::zbuf_slice::ZbufSliceLentStorage> QueryValueZbufLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside QueryValueZbufStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (QueryValueZbufStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait QueryValueZbufFrom<'f>: QueryValueZbufStorage + super::encoding::EncodingFrom<'f> + super::query_value::QueryValueFrom<'f> + super::zbuf_slice::ZbufSliceFrom<'f> {
    /// Read a `QueryValueZbufIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, after_shm: u8) -> QueryValueZbufIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut QueryValueZbufIn<Self>, after_shm: u8)
    where
        Self: Sized;
}

impl<'f, S: QueryValueZbufStorage + super::encoding::EncodingFrom<'f> + super::query_value::QueryValueFrom<'f> + super::zbuf_slice::ZbufSliceFrom<'f>> QueryValueZbufFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, after_shm: u8) -> QueryValueZbufIn<S> {
        QueryValueZbufIn::<S>::read(cursor, after_shm)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut QueryValueZbufIn<S>, after_shm: u8) {
        QueryValueZbufIn::<S>::read_into(cursor, out, after_shm);
    }
}

/// What a table of `QueryValueZbufIn`, or of a codec it holds, asks of a
/// storage profile beside QueryValueZbufStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait QueryValueZbufStated: QueryValueZbufStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<QueryValueZbufSlicesField> + super::encoding::EncodingStated + super::query_value::QueryValueStated + super::zbuf_slice::ZbufSliceStated {}

impl<S: QueryValueZbufStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<QueryValueZbufSlicesField> + super::encoding::EncodingStated + super::query_value::QueryValueStated + super::zbuf_slice::ZbufSliceStated> QueryValueZbufStated for S {}

/// What an encode of `QueryValueZbufIn` asks of a storage profile beside
/// QueryValueZbufStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (QueryValueZbufStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait QueryValueZbufWrite: QueryValueZbufStorage + super::encoding::EncodingWrite + super::query_value::QueryValueWrite + super::zbuf_slice::ZbufSliceWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &QueryValueZbufIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: QueryValueZbufStorage + super::encoding::EncodingWrite + super::query_value::QueryValueWrite + super::zbuf_slice::ZbufSliceWrite> QueryValueZbufWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &QueryValueZbufIn<S>, w: &mut K) -> Result<(), K::Error> {
        QueryValueZbufWire::write_printed(value, w)
    }
}
/// The group `QueryValueZbufAfterShm` as `QueryValueZbufOwned` holds it, in the storage
/// profile `S`.
#[allow(dead_code)]
pub type QueryValueZbufAfterShmOwned<S> = QueryValueZbufAfterShm<EncodingOwned<S>, ::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField>>::List<ZbufSliceOwned<S>>, 4294967295>, QueryValueOwned<S>>;

// `QueryValueZbufIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `QueryValueZbuf<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `QueryValueZbufOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct QueryValueZbufIn<S: QueryValueZbufStorage> {
    pub after_shm: QueryValueZbufAfterShmOwned<S>,
    pub slice_count: ::sce_forge_runtime::codec::Maybe<u32>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type QueryValueZbuf<'a> = QueryValueZbufIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type QueryValueZbufOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = QueryValueZbufIn<S>;

impl<S: QueryValueZbufStorage> Default for QueryValueZbufIn<S> {
    fn default() -> Self {
        Self {
            after_shm: Default::default(),
            slice_count: Default::default(),
        }
    }
}

// `QueryValueZbuf` is not a table of its value's layout (docs/adr/0180, D1):
// its caller hands it flag inputs, which no table reads, so every build reads and writes it by its printed body.

// `QueryValueZbuf` by the size model (docs/adr/0203): printed: no table states it, since its caller hands it flag inputs, which no table reads.

#[allow(dead_code)]
impl<S: QueryValueZbufStorage> QueryValueZbufIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>, after_shm: u8) -> Result<Self, CodecError> where S: QueryValueZbufFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self, after_shm: u8) -> Result<(), CodecError> where S: QueryValueZbufFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, after_shm))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self, after_shm: u8) where S: QueryValueZbufFrom<'f> {
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = after_shm;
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
        let value_len = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        _out.after_shm = if (after_shm & 0x01u8) != 0 { QueryValueZbufAfterShm::AfterShm { encoding: Default::default(), slices: Default::default(), value_len: Default::default() } } else { QueryValueZbufAfterShm::NotAfterShm { value: Default::default() } };
        if let QueryValueZbufAfterShm::NotAfterShm { value: _p, .. } = &mut _out.after_shm {
            if (after_shm & 0x01u8) == 0 {
            cursor.within(value_len, |_inner| QueryValueOwned::<S>::read_into(_inner, _p));
        } else {
            cursor.fail(CodecError::PresentIfMismatch);
        }
        }
        if let QueryValueZbufAfterShm::AfterShm { encoding: _p, .. } = &mut _out.after_shm {
            if (after_shm & 0x01u8) != 0 {
            EncodingOwned::<S>::read_into(cursor, _p);
        } else {
            cursor.fail(CodecError::PresentIfMismatch);
        }
        }
        let slice_count = if (after_shm & 0x01u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u32(cursor);
            Some(_v)
        } else {
            None
        };
        if let QueryValueZbufAfterShm::AfterShm { slices: _p, .. } = &mut _out.after_shm {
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
        if let QueryValueZbufAfterShm::AfterShm { value_len: _p_value_len, .. } = &mut _out.after_shm {
            *_p_value_len = value_len;
        }
        _out.slice_count = slice_count.into();

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>, after_shm: u8) -> Self where S: QueryValueZbufFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, after_shm);
        _out
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: QueryValueZbufWrite {
        QueryValueZbufWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: QueryValueZbufWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The fields `after_shm` decide (docs/adr/0065 §6 R4b, R4c): a value holds the
/// ones of one arm, and `QueryValueZbuf` derives the gates from which.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueryValueZbufAfterShm<Encoding, Slices, Value> {
    /// While `after_shm` holds.
    AfterShm {
        /// The `encoding` field.
        encoding: Encoding,
        /// The `slices` field.
        slices: Slices,
        /// The `value_len` field.
        value_len: u64,
    },
    /// While `after_shm` does not hold.
    NotAfterShm {
        /// The `value` field.
        value: Value,
    },
}

impl<Encoding: Default, Slices: Default, Value: Default> Default for QueryValueZbufAfterShm<Encoding, Slices, Value> {
    /// The arm held while `after_shm` does not hold, each field at its type's default.
    fn default() -> Self {
        Self::NotAfterShm { value: Default::default(), }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// The forms of `QueryValueZbuf` its printed body writes, each read through these
/// accessors and written by the form the build gives the codec. A length,
/// a count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`QueryValueZbufSource`], by filling the
/// parts ([`QueryValueZbufParts::of`]).
#[doc(hidden)]
pub trait QueryValueZbufForm: ::sce_forge_runtime::__private::Form {
    /// The fields `after_shm` decides, held together (docs/adr/0065 §6 R4).
    fn after_shm(&self) -> QueryValueZbufAfterShm<&impl super::encoding::EncodingForm, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, &impl super::query_value::QueryValueForm>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: QueryValueZbufForm + ?Sized> QueryValueZbufForm for &T {
    fn after_shm(&self) -> QueryValueZbufAfterShm<&impl super::encoding::EncodingForm, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, &impl super::query_value::QueryValueForm> {
        (**self).after_shm()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `QueryValueZbuf` says: its presented fields, each in the type
/// its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`QueryValueZbufParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait QueryValueZbufSource {
    /// The fields `after_shm` decides, held together (docs/adr/0065 §6 R4).
    fn after_shm(&self) -> QueryValueZbufAfterShmParts<'_>;
}

/// The group `QueryValueZbufAfterShm` as `QueryValueZbufParts` holds it.
#[allow(dead_code)]
pub type QueryValueZbufAfterShmParts<'a> = QueryValueZbufAfterShm<super::encoding::EncodingParts<'a>, ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::zbuf_slice::ZbufSliceParts<'a>>, 4294967295>, super::query_value::QueryValueParts<'a>>;

/// A value of `QueryValueZbuf` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct QueryValueZbufParts<'a> {
    /// The fields `after_shm` decides, held together (docs/adr/0065 §6 R4).
    pub after_shm: QueryValueZbufAfterShmParts<'a>,
}

impl<'a> ::sce_forge_runtime::__private::Form for QueryValueZbufParts<'a> {}

impl<'a> QueryValueZbufForm for QueryValueZbufParts<'a> {
    fn after_shm(&self) -> QueryValueZbufAfterShm<&impl super::encoding::EncodingForm, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, &impl super::query_value::QueryValueForm> {
        match &self.after_shm {
            QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => QueryValueZbufAfterShm::AfterShm { encoding, slices: slices.iter(), value_len: *value_len },
            QueryValueZbufAfterShm::NotAfterShm { value } => QueryValueZbufAfterShm::NotAfterShm { value },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryValueZbufWire::write_printed(self, w)
    }
}

#[allow(dead_code)]
impl<'a> QueryValueZbufParts<'a> {
    /// The parts of what `src` says, each accessor of [`QueryValueZbufSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: QueryValueZbufSource + ?Sized>(src: &'a S) -> Self {
        Self {
            after_shm: src.after_shm(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryValueZbufWire::encode_form(self, w)
    }
}

impl<S: QueryValueZbufWrite> ::sce_forge_runtime::__private::Form for QueryValueZbufOwned<S> {}

impl<S: QueryValueZbufWrite> QueryValueZbufForm for QueryValueZbufOwned<S> {
    fn after_shm(&self) -> QueryValueZbufAfterShm<&impl super::encoding::EncodingForm, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, &impl super::query_value::QueryValueForm> {
        match &self.after_shm {
            QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => QueryValueZbufAfterShm::AfterShm { encoding, slices: slices.list_iter(), value_len: *value_len },
            QueryValueZbufAfterShm::NotAfterShm { value } => QueryValueZbufAfterShm::NotAfterShm { value },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryValueZbufWire::write_printed(self, w)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for QueryValueZbufView<'a> {}

impl<'a> QueryValueZbufForm for QueryValueZbufView<'a> {
    fn after_shm(&self) -> QueryValueZbufAfterShm<&impl super::encoding::EncodingForm, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::zbuf_slice::ZbufSliceForm> + Clone, 4294967295>, &impl super::query_value::QueryValueForm> {
        match &self.after_shm {
            QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => QueryValueZbufAfterShm::AfterShm { encoding, slices: slices.iter(), value_len: *value_len },
            QueryValueZbufAfterShm::NotAfterShm { value } => QueryValueZbufAfterShm::NotAfterShm { value },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryValueZbufWire::write_printed(self, w)
    }
}

/// The codec `QueryValueZbuf` itself: what writes a form of its value (its value,
/// its view or its parts, [`QueryValueZbufParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryValueZbufWire;

#[allow(dead_code)]
impl QueryValueZbufWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `QueryValueZbuf::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: QueryValueZbufForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The flag-input `after_shm` that `src` says: set exactly when the value holds the side of `after_shm` present while it holds.
    /// A parent hands the decode this bit and derives it from here for the
    /// encode.
    pub fn input_after_shm<S: QueryValueZbufForm + ?Sized>(src: &S) -> bool {
        matches!(QueryValueZbufForm::after_shm(src), QueryValueZbufAfterShm::AfterShm { .. })
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: QueryValueZbufForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        let (_m_encoding, _m_slices, _m_value_len, _m_value) = match src.after_shm() {
            QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => (Some(encoding), Some(slices), Some(value_len), None),
            QueryValueZbufAfterShm::NotAfterShm { value } => (None, None, None, Some(value)),
        };
        let after_shm: u8 = u8::from(matches!(QueryValueZbufForm::after_shm(src), QueryValueZbufAfterShm::AfterShm { .. }));
        let _k_slices: usize = _m_slices.clone().map_or(0, |_l| _l.len());
        let _s_value: usize = match _m_value {
            Some(_v) => super::query_value::QueryValueWire::size_of(_v),
            None => 0,
        };
        let _f_d_value_len: Option<usize> = if _m_value.is_some() { Some(_s_value) } else { None };
        let _d_value_len: u64 = match _f_d_value_len {
            Some(_n) => ::sce_forge_runtime::codec::widen_usize(_n),
            None => _m_value_len.unwrap_or_default(),
        };
        let _f_d_slice_count: Option<usize> = if _m_slices.clone().is_some() { Some(_k_slices) } else { None };
        let _d_slice_count: u32 = _f_d_slice_count.unwrap_or(0) as u32;
        ::sce_forge_runtime::cold::put_vle(w, _d_value_len, 64)?;
        if let Some(_v) = _m_value {
            super::query_value::QueryValueForm::write_form(_v, w)?;
        }
        if let Some(_v) = _m_encoding {
            super::encoding::EncodingForm::write_form(_v, w)?;
        }
        if (after_shm & 0x1) != 0 {
            ::sce_forge_runtime::cold::put_vle(w, u64::from(_d_slice_count), 32)?;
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
    pub fn size_of<S: QueryValueZbufForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        let (_m_encoding, _m_slices, _m_value_len, _m_value) = match src.after_shm() {
            QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => (Some(encoding), Some(slices), Some(value_len), None),
            QueryValueZbufAfterShm::NotAfterShm { value } => (None, None, None, Some(value)),
        };
        let after_shm: u8 = u8::from(matches!(QueryValueZbufForm::after_shm(src), QueryValueZbufAfterShm::AfterShm { .. }));
        let _k_slices: usize = _m_slices.clone().map_or(0, |_l| _l.len());
        let _s_value: usize = match _m_value {
            Some(_v) => super::query_value::QueryValueWire::size_of(_v),
            None => 0,
        };
        let _f_d_value_len: Option<usize> = if _m_value.is_some() { Some(_s_value) } else { None };
        let _d_value_len: u64 = match _f_d_value_len {
            Some(_n) => ::sce_forge_runtime::codec::widen_usize(_n),
            None => _m_value_len.unwrap_or_default(),
        };
        let _f_d_slice_count: Option<usize> = if _m_slices.clone().is_some() { Some(_k_slices) } else { None };
        let _d_slice_count: u32 = _f_d_slice_count.unwrap_or(0) as u32;
        _n += ::sce_forge_runtime::codec::vle_width(_d_value_len, 64);
        if let Some(_v) = _m_value {
            _n += super::query_value::QueryValueWire::size_of(_v);
        }
        if let Some(_v) = _m_encoding {
            _n += super::encoding::EncodingWire::size_of(_v);
        }
        if (after_shm & 0x1) != 0 {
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

impl<S: QueryValueZbufForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for QueryValueZbufWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as QueryValueZbufForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl QueryValueZbufWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: QueryValueZbufForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: QueryValueZbufForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as QueryValueZbufForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `QueryValueZbufView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait QueryValueZbufHook<'f>: super::query_value::QueryValueHook<'f> + super::encoding::EncodingHook<'f> + super::zbuf_slice::ZbufSliceHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::query_value::QueryValueHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::encoding::EncodingHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::zbuf_slice::ZbufSliceHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::query_value::QueryValueHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::encoding::EncodingHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::zbuf_slice::ZbufSliceHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::query_value::QueryValueHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::encoding::EncodingHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::zbuf_slice::ZbufSliceHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::query_value::QueryValueHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::encoding::EncodingHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::zbuf_slice::ZbufSliceHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> QueryValueZbufHook<'f> for H where H: super::query_value::QueryValueHook<'f> + super::encoding::EncodingHook<'f> + super::zbuf_slice::ZbufSliceHook<'f> {}

/// A `QueryValueZbufHook` as the hook the table of `QueryValueZbufView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct QueryValueZbufTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + QueryValueZbufHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for QueryValueZbufTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as QueryValueZbufHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as QueryValueZbufHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as QueryValueZbufHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as QueryValueZbufHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `QueryValueZbuf` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct QueryValueZbufWalk;

impl ::sce_forge_runtime::codec::ListWalk<1> for QueryValueZbufWalk {
    type Entry<'b> = QueryValueZbufView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 1]) -> Self::Entry<'b> {
        QueryValueZbufView::read_with(_r, _a[0], &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 1]) {  }
}

impl<'f, H: QueryValueZbufHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 1> for QueryValueZbufWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 1], _h: &mut H) -> Self::Entry<'f> {
        QueryValueZbufView::read_with(_r, _a[0], _h)
    }
}

/// The number each carrier of `QueryValueZbuf` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for QueryValueZbufView<'a> {
    #[inline]
    fn carrier(&self, _field: u8) -> u64 {
        0
    }
}
// `QueryValueZbufView` is what a decode of `QueryValueZbuf` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `QueryValueZbuf` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `QueryValueZbuf::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
/// How `slices` reads its entries: the walk of every list of `ZbufSliceView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type QueryValueZbufSlicesWalk = super::zbuf_slice::ZbufSliceWalk;

/// The group `QueryValueZbufAfterShm` as `QueryValueZbufView` holds it.
#[allow(dead_code)]
pub type QueryValueZbufAfterShmView<'a> = QueryValueZbufAfterShm<EncodingView<'a>, Bounded<ListView<'a, super::zbuf_slice::ZbufSliceWalk, 0>, 4294967295>, QueryValueView<'a>>;

#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct QueryValueZbufView<'a> {
    pub after_shm: QueryValueZbufAfterShmView<'a>,
    pub slice_count: ::sce_forge_runtime::codec::Maybe<u32>,
}
#[allow(dead_code)]
impl<'a> QueryValueZbufView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`QueryValueZbufIn::decode`], held as a view. On success the
    /// cursor advances past the consumed bytes; on a refusal it does not move.
    /// The view is the value its read builds, answered as it is: no default of
    /// it is made first and copied over (docs/adr/0137).
    pub fn decode(cursor: &mut SceCursor<'a>, after_shm: u8) -> Result<Self, CodecError> {
        cursor.read_frame(|cursor| Self::read(cursor, after_shm))
    }

    /// [`Self::decode`] into a destination the caller owns: the view its one
    /// read builds, stored there ([`Self::read_into`], docs/adr/0227). On
    /// `Err`, `_out` holds what the reads made of the frame and is not to be
    /// read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self, after_shm: u8) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, after_shm))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view built
    /// once from what its reads return (docs/adr/0128): a view is a value of a
    /// few words, so no field of it is written first with a default and then
    /// with what the frame says, and no arm's body is installed before it is
    /// read. Every read is total, each refusal is recorded in the reader and the
    /// first of them is the frame's verdict.
    ///
    /// No read of this view reaches a chain, so no hook is shown an entry: the
    /// body is read here, one function whatever hook [`Self::read_with`] is
    /// handed (docs/adr/0195), and a view that embeds, dispatches to or lists
    /// this one reads it through this one function, out of line where the set
    /// reads it from two sites or more so that no site holds a copy
    /// (docs/adr/0136, docs/adr/0137).
    pub fn read(cursor: &mut SceReader<'a>, after_shm: u8) -> Self {
        let _hook = &mut ();
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = after_shm;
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
        let value_len = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        #[allow(clippy::needless_late_init)]
        let value: Option<QueryValueView<'a>>;
        if (after_shm & 0x01u8) == 0 {
            value = cursor.within(value_len, |_inner| Some(QueryValueView::read_with(_inner, _hook)));
        } else {
            value = Default::default();
        }
        #[allow(clippy::needless_late_init)]
        let encoding: Option<EncodingView<'a>>;
        if (after_shm & 0x01u8) != 0 {
            encoding = Some(EncodingView::read_with(cursor, _hook));
        } else {
            encoding = Default::default();
        }
        let slice_count = if (after_shm & 0x01u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u32(cursor);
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
            slices = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            slices = None;
        }
        if cursor.failed() {
            return Self::default();
        }
        Self {
            after_shm: if (after_shm & 0x01u8) != 0 { QueryValueZbufAfterShm::AfterShm { encoding: encoding.unwrap_or_default(), slices: slices.unwrap_or_default(), value_len } } else { QueryValueZbufAfterShm::NotAfterShm { value: value.unwrap_or_default() } },
            slice_count: slice_count.into(),
        }

    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195).
    #[inline(always)]
    pub fn read_with<H: QueryValueZbufHook<'a>>(cursor: &mut SceReader<'a>, after_shm: u8, _hook: &mut H) -> Self {
        Self::read(cursor, after_shm)
    }

    /// [`Self::read`] into `_out`, the place the caller names
    /// (docs/adr/0227): the view holds no body, so it is a value of a few
    /// words, and its value read is its one body, stored whole here
    /// (docs/adr/0128; docs/adr/0227, amendment of 2026-12-13). On a refusal
    /// `_out` holds what the reads made of the frame and is not to be read.
    #[inline(always)]
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self, after_shm: u8) {
        *_out = Self::read(cursor, after_shm);
    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook: no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195, docs/adr/0227).
    #[inline(always)]
    pub fn read_into_with<H: QueryValueZbufHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, after_shm: u8, _hook: &mut H) {
        Self::read_into(cursor, _out, after_shm);
    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: QueryValueZbufHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, after_shm: u8, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, after_shm, hook))
    }

    /// Fill `_out`, the builder form [`QueryValueZbufIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut QueryValueZbufIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: QueryValueZbufLentStorage {
        match &self.after_shm {
            QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => {
                let mut _o_encoding: EncodingOwned<::sce_forge_runtime::codec::Lent<'a, D>> = Default::default();
                encoding.into_builder(&mut _o_encoding)?;
                let mut _o_slices: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField>>::List<ZbufSliceOwned<::sce_forge_runtime::codec::Lent<'a, D>>>, 4294967295> = Default::default();
                _o_slices.refill(|_vec| {
                    for _e in slices.iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?;
                let mut _o_value_len: u64 = Default::default();
                _o_value_len = *value_len;
                _out.after_shm = QueryValueZbufAfterShm::AfterShm { encoding: _o_encoding, slices: _o_slices, value_len: _o_value_len };
            }
            QueryValueZbufAfterShm::NotAfterShm { value } => {
                let mut _o_value: QueryValueOwned<::sce_forge_runtime::codec::Lent<'a, D>> = Default::default();
                value.into_builder(&mut _o_value)?;
                _out.after_shm = QueryValueZbufAfterShm::NotAfterShm { value: _o_value };
            }
        }
        _out.slice_count = self.slice_count.clone();
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`QueryValueZbufIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        QueryValueZbufWire::encode_form(self, w)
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
}

// ── Owned projection (storage-parameterised native form) ─────────────
// `QueryValueZbuf<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `QueryValueZbufOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `QueryValueZbufOwned<Heap>` holds growable
// containers with the declared capacities advisory, `QueryValueZbufOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `QueryValueZbufOwned` alone is the build's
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
// `let v: QueryValueZbufOwned = QueryValueZbufOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `QueryValueZbuf<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> QueryValueZbufIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryValueZbufLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`QueryValueZbufOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: QueryValueZbufFrom<'a>>(self) -> Result<QueryValueZbufOwned<S>, CodecError> {
        Ok(QueryValueZbufOwned {
            after_shm: match self.after_shm { QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => QueryValueZbufAfterShm::AfterShm { encoding: encoding.try_into_owned_in::<S>()?, slices: ::sce_forge_runtime::codec::try_collect_bounded(slices, |_e| _e.try_into_owned_in::<S>())?, value_len }, QueryValueZbufAfterShm::NotAfterShm { value } => QueryValueZbufAfterShm::NotAfterShm { value: value.try_into_owned_in::<S>()? }, },
            slice_count: self.slice_count,
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<QueryValueZbufOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: QueryValueZbufStorage> QueryValueZbufOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<QueryValueZbufIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut QueryValueZbufIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        match &self.after_shm {
            QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => {
                let mut _o_encoding: EncodingOwned<::sce_forge_runtime::codec::Lent<'o, S>> = Default::default();
                encoding.as_borrowed_into(&mut _o_encoding);
                let mut _o_slices: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsList<QueryValueZbufSlicesField>>::List<ZbufSliceOwned<::sce_forge_runtime::codec::Lent<'o, S>>>, 4294967295> = Default::default();
                _o_slices.refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, slices.inner(), |_e| Ok(_e.as_borrowed())))?;
                let mut _o_value_len: u64 = Default::default();
                _o_value_len = *value_len;
                _out.after_shm = QueryValueZbufAfterShm::AfterShm { encoding: _o_encoding, slices: _o_slices, value_len: _o_value_len };
            }
            QueryValueZbufAfterShm::NotAfterShm { value } => {
                let mut _o_value: QueryValueOwned<::sce_forge_runtime::codec::Lent<'o, S>> = Default::default();
                value.as_borrowed_into(&mut _o_value);
                _out.after_shm = QueryValueZbufAfterShm::NotAfterShm { value: _o_value };
            }
        }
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
    pub fn transcode_in<D: for<'x> QueryValueZbufFrom<'x>>(&self) -> Result<QueryValueZbufOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `QueryValueZbuf` asks of a storage profile
/// beside QueryValueZbufStorage: that it is an origin profile, and
/// that each byte string and text of `QueryValueZbuf` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait QueryValueZbufOrigin: QueryValueZbufStorage + ::sce_forge_runtime::codec::OriginStorage + super::encoding::EncodingOrigin + super::query_value::QueryValueOrigin + super::zbuf_slice::ZbufSliceOrigin {}

impl<S: QueryValueZbufStorage + ::sce_forge_runtime::codec::OriginStorage + super::encoding::EncodingOrigin + super::query_value::QueryValueOrigin + super::zbuf_slice::ZbufSliceOrigin> QueryValueZbufOrigin for S {}

#[allow(dead_code)]
impl<'a, D> QueryValueZbufIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryValueZbufLentStorage {
    /// Project this borrowed view into an owned [`QueryValueZbufOwned`]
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
    pub fn try_into_owned_in_origin<S: QueryValueZbufOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<QueryValueZbufOwned<S>, CodecError> {
        Ok(QueryValueZbufOwned {
            after_shm: match self.after_shm { QueryValueZbufAfterShm::AfterShm { encoding, slices, value_len } => QueryValueZbufAfterShm::AfterShm { encoding: encoding.try_into_owned_in_origin::<S>(origin)?, slices: ::sce_forge_runtime::codec::try_collect_bounded(slices, |_e| _e.try_into_owned_in_origin::<S>(origin))?, value_len }, QueryValueZbufAfterShm::NotAfterShm { value } => QueryValueZbufAfterShm::NotAfterShm { value: value.try_into_owned_in_origin::<S>(origin)? }, },
            slice_count: self.slice_count,
        })
    }
}