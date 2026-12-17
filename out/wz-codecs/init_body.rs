// SCE-MAP: init_body:67 :: _forge_body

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
/// The field `zid` of `InitBody`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct InitBodyZidField;

impl ::sce_forge_runtime::codec::HoldsBytes<InitBodyZidField> for ::sce_forge_runtime::codec::Inline {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}


/// The field `cookie` of `InitBody`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct InitBodyCookieField;

impl ::sce_forge_runtime::codec::HoldsBytes<InitBodyCookieField> for ::sce_forge_runtime::codec::Inline {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<65535, ::sce_forge_runtime::portable::Inline>;
}


/// What `InitBodyIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait InitBodyStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<InitBodyZidField> + ::sce_forge_runtime::codec::HoldsBytes<InitBodyCookieField> {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<InitBodyZidField> + ::sce_forge_runtime::codec::HoldsBytes<InitBodyCookieField>> InitBodyStorage for S {}

/// What `InitBodyIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `InitBody` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait InitBodyLentStorage: ::core::fmt::Debug + Clone + PartialEq {}

impl<D: ::core::fmt::Debug + Clone + PartialEq> InitBodyLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside InitBodyStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (InitBodyStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait InitBodyFrom<'f>: InitBodyStorage + ::sce_forge_runtime::codec::StoresBytes<'f, InitBodyZidField> + ::sce_forge_runtime::codec::StoresBytes<'f, InitBodyCookieField> {
    /// Read a `InitBodyIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, s: u8, a: u8) -> InitBodyIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut InitBodyIn<Self>, s: u8, a: u8)
    where
        Self: Sized;
}

impl<'f, S: InitBodyStorage + ::sce_forge_runtime::codec::StoresBytes<'f, InitBodyZidField> + ::sce_forge_runtime::codec::StoresBytes<'f, InitBodyCookieField>> InitBodyFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, s: u8, a: u8) -> InitBodyIn<S> {
        InitBodyIn::<S>::read(cursor, s, a)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut InitBodyIn<S>, s: u8, a: u8) {
        InitBodyIn::<S>::read_into(cursor, out, s, a);
    }
}

/// What a table of `InitBodyIn`, or of a codec it holds, asks of a
/// storage profile beside InitBodyStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait InitBodyStated: InitBodyStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesBytes<InitBodyZidField> + ::sce_forge_runtime::table::StatesBytes<InitBodyCookieField> {}

impl<S: InitBodyStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesBytes<InitBodyZidField> + ::sce_forge_runtime::table::StatesBytes<InitBodyCookieField>> InitBodyStated for S {}

/// What an encode of `InitBodyIn` asks of a storage profile beside
/// InitBodyStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (InitBodyStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait InitBodyWrite: InitBodyStorage {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &InitBodyIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: InitBodyStorage> InitBodyWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &InitBodyIn<S>, w: &mut K) -> Result<(), K::Error> {
        InitBodyWire::write_printed(value, w)
    }
}
// `InitBodyIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `InitBody<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `InitBodyOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct InitBodyIn<S: InitBodyStorage> {
    pub version: u8,
    pub cbyte: u8,
    pub zid: ::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsBytes<InitBodyZidField>>::Bytes, 16, 1>,
    pub s: Option<InitBodyS>,
    pub cookie_len: ::sce_forge_runtime::codec::Maybe<u64>,
    pub cookie: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsBytes<InitBodyCookieField>>::Bytes, 65535>>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type InitBody<'a> = InitBodyIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type InitBodyOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = InitBodyIn<S>;

impl<S: InitBodyStorage> Default for InitBodyIn<S> {
    fn default() -> Self {
        Self {
            version: Default::default(),
            cbyte: Default::default(),
            zid: Default::default(),
            s: Default::default(),
            cookie_len: Default::default(),
            cookie: Default::default(),
        }
    }
}

// `InitBody` is not a table of its value's layout (docs/adr/0180, D1):
// its caller hands it flag inputs, which no table reads, so every build reads and writes it by its printed body.

// `InitBody` by the size model (docs/adr/0203): printed: no table states it, since its caller hands it flag inputs, which no table reads.

#[allow(dead_code)]
impl<S: InitBodyStorage> InitBodyIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>, s: u8, a: u8) -> Result<Self, CodecError> where S: InitBodyFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out, s, a)?;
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self, s: u8, a: u8) -> Result<(), CodecError> where S: InitBodyFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, s, a))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    #[inline(never)]
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self, s: u8, a: u8) where S: InitBodyFrom<'f> {
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = s;
        let _ = a;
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
        let version = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let cbyte = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let zid = {
            let _len = (cbyte >> 4) & 0xF;
            let _n = cursor.settle((_len as usize).checked_add(1).ok_or(CodecError::LengthOutOfRange));
            ::sce_forge_runtime::cold::take_slice(cursor, _n)
        };
        let zid = cursor.settle(::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(zid)).ok_or(CodecError::LengthOutOfRange));
        let zid = cursor.hold(zid.store::<S, InitBodyZidField>());
        let sn_res = if (s & 0x01u8) != 0 {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            Some(raw[0])
        } else {
            None
        };
        let batch_size = if (s & 0x01u8) != 0 {
            let raw = cursor.take_array::<2>();
            Some(raw[0] as u16 | ((raw[1] as u16) << 8))
        } else {
            None
        };
        let cookie_len = if (a & 0x01u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u64(cursor);
            Some(_v)
        } else {
            None
        };
        let cookie = if let Some(_len) = cookie_len {
            if _len > 65535 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = _len as usize;
            Some(::sce_forge_runtime::cold::take_slice(cursor, _n))
        } else {
            None
        };
        let cookie = cursor.settle(cookie.map(|_v| ::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(_v)).ok_or(CodecError::LengthOutOfRange)).transpose());
        let cookie = cursor.hold(cookie.map(|_v| _v.store::<S, InitBodyCookieField>()).transpose());
        _out.version = version;
        _out.cbyte = cbyte;
        _out.zid = zid;
        if cursor.clean() {
            _out.s = if (s & 0x01u8) != 0 { Some(InitBodyS { sn_res: sn_res.unwrap_or_default(), batch_size: batch_size.unwrap_or_default() }) } else { None };
        }
        _out.cookie_len = cookie_len.into();
        _out.cookie = cookie.into();

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>, s: u8, a: u8) -> Self where S: InitBodyFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, s, a);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): `InitBody` is its own view and holds no chain,
    /// so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_with<'f, H>(cursor: &mut SceReader<'f>, s: u8, a: u8, _hook: &mut H) -> Self where S: InitBodyFrom<'f> {
        Self::read(cursor, s, a)
    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook (docs/adr/0227): `InitBody` is its own view
    /// and holds no chain, so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_into_with<'f, H>(cursor: &mut SceReader<'f>, _out: &mut Self, s: u8, a: u8, _hook: &mut H) where S: InitBodyFrom<'f> {
        Self::read_into(cursor, _out, s, a);
    }

    // RFC §synth-5-B flags primitive: per-bit-range accessors over
    // the carrier field. Single-bit (width=1) reads as bool; multi-bit
    // (width>=2) reads as the smallest unsigned integer that fits the
    // range. Setters mask + shift on the way in so out-of-range
    // callers can't corrupt sibling bits. Wire layout is unchanged —
    // the carrier still occupies its declared bytes.
    pub fn whatami(&self) -> u8 {
        self.cbyte & 0x03
    }

    pub fn set_whatami(&mut self, v: u8) {
        self.cbyte = (self.cbyte & !0x03) | (v & 0x03);
    }

    pub fn zid_len_m1(&self) -> u8 {
        (self.cbyte >> 4) & 0x0F
    }

    pub fn set_zid_len_m1(&mut self, v: u8) {
        self.cbyte = (self.cbyte & !0xF0) | ((v & 0x0F) << 4);
    }

    /// The largest frame of this codec: no value encodes to more bytes.
    /// What `encode_to_vec` reserves, and the size of a caller-owned
    /// `SliceSink` that holds every frame.
    pub const MAX_ENCODED_BYTES: usize = 65565;

    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: InitBodyWrite {
        InitBodyWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: InitBodyWrite {
            let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The fields `S` decide (docs/adr/0065 §6 R4b), present together
/// while `S` holds: a value holds all of them or none, and `InitBody`
/// derives the gate from which.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InitBodyS {
    /// The `sn_res` field.
    pub sn_res: u8,
    /// The `batch_size` field.
    pub batch_size: u16,
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// The forms of `InitBody` its printed body writes, each read through these
/// accessors and written by the form the build gives the codec. A length,
/// a count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`InitBodySource`], by filling the
/// parts ([`InitBodyParts::of`]).
#[doc(hidden)]
pub trait InitBodyForm: ::sce_forge_runtime::__private::Form {
    /// The `version` field.
    fn version(&self) -> u8;
    /// The `cbyte` field.
    fn cbyte(&self) -> u8;
    /// The `zid` field.
    fn zid(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16, 1>;
    /// The `cookie` field.
    fn cookie(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 65535>>;
    /// The fields `S` decides, held together (docs/adr/0065 §6 R4).
    fn s(&self) -> Option<InitBodyS>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: InitBodyForm + ?Sized> InitBodyForm for &T {
    fn version(&self) -> u8 {
        (**self).version()
    }
    fn cbyte(&self) -> u8 {
        (**self).cbyte()
    }
    fn zid(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16, 1> {
        (**self).zid()
    }
    fn cookie(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 65535>> {
        (**self).cookie()
    }
    fn s(&self) -> Option<InitBodyS> {
        (**self).s()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `InitBody` says: its presented fields, each in the type
/// its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`InitBodyParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait InitBodySource {
    /// The `version` field.
    fn version(&self) -> u8;
    /// The `cbyte` field.
    fn cbyte(&self) -> u8;
    /// The `zid` field.
    fn zid(&self) -> ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'_>, 16, 1>;
    /// The `cookie` field.
    fn cookie(&self) -> Option<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'_>, 65535>>;
    /// The fields `S` decides, held together (docs/adr/0065 §6 R4).
    fn s(&self) -> Option<InitBodyS>;
}

/// A value of `InitBody` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct InitBodyParts<'a> {
    /// The `version` field.
    pub version: u8,
    /// The `cbyte` field.
    pub cbyte: u8,
    /// The `zid` field.
    pub zid: ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'a>, 16, 1>,
    /// The `cookie` field.
    pub cookie: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'a>, 65535>>,
    /// The fields `S` decides, held together (docs/adr/0065 §6 R4).
    pub s: Option<InitBodyS>,
}

impl<'a> ::sce_forge_runtime::__private::Form for InitBodyParts<'a> {}

impl<'a> InitBodyForm for InitBodyParts<'a> {
    fn s(&self) -> Option<InitBodyS> {
        self.s
    }
    fn version(&self) -> u8 {
        self.version
    }
    fn cbyte(&self) -> u8 {
        self.cbyte
    }
    fn zid(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16, 1> {
        self.zid
    }
    fn cookie(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 65535>> {
        self.cookie.as_option().copied()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        InitBodyWire::write_printed(self, w)
    }
}

#[allow(dead_code)]
impl<'a> InitBodyParts<'a> {
    /// The parts of what `src` says, each accessor of [`InitBodySource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: InitBodySource + ?Sized>(src: &'a S) -> Self {
        Self {
            version: src.version(),
            cbyte: src.cbyte(),
            zid: src.zid(),
            cookie: src.cookie().into(),
            s: src.s(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        InitBodyWire::encode_form(self, w)
    }
}

impl<S: InitBodyWrite> ::sce_forge_runtime::__private::Form for InitBodyOwned<S> {}

impl<S: InitBodyWrite> InitBodyForm for InitBodyOwned<S> {
    fn s(&self) -> Option<InitBodyS> {
        self.s
    }
    fn version(&self) -> u8 {
        self.version
    }
    fn cbyte(&self) -> u8 {
        self.cbyte
    }
    fn zid(&self) -> ::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16, 1> {
        self.zid.as_bytes()
    }
    fn cookie(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 65535>> {
        self.cookie.as_option().map(::sce_forge_runtime::codec::Bounded::as_bytes)
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        InitBodyWire::write_printed(self, w)
    }
}

/// The codec `InitBody` itself: what writes a form of its value (its value,
/// its view or its parts, [`InitBodyParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InitBodyWire;

#[allow(dead_code)]
impl InitBodyWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `InitBody::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: InitBodyForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The flag-input `S` that `src` says: set exactly when the value holds the side of `S` present while it holds.
    /// A parent hands the decode this bit and derives it from here for the
    /// encode.
    pub fn input_s<S: InitBodyForm + ?Sized>(src: &S) -> bool {
        InitBodyForm::s(src).is_some()
    }

    /// The flag-input `A` that `src` says: set exactly when `cookie` is present.
    /// A parent hands the decode this bit and derives it from here for the
    /// encode.
    pub fn input_a<S: InitBodyForm + ?Sized>(src: &S) -> bool {
        InitBodyForm::cookie(src).is_some()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: InitBodyForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        let (_m_sn_res, _m_batch_size) = match src.s() {
            Some(InitBodyS { sn_res, batch_size }) => (Some(sn_res), Some(batch_size)),
            None => (None, None),
        };
        let a: u8 = u8::from(InitBodyForm::cookie(src).is_some());
        let _n_d_cbyte_zid_len_m1_0: usize = src.zid().len() - 1;
        let _n_d_cookie_len_0: usize = match src.cookie() {
            Some(_v) => _v.len(),
            None => 0,
        };
        let _f_d_cookie_len: Option<usize> = if src.cookie().is_some() { Some(_n_d_cookie_len_0) } else { None };
        let _d_cookie_len: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_cookie_len.unwrap_or(0));
        let _v_cbyte_zid_len_m1: u8 = _n_d_cbyte_zid_len_m1_0 as u8;
        let _c_cbyte: u8 = (src.cbyte() & !0xF0) | (_v_cbyte_zid_len_m1 << 4);
        ::sce_forge_runtime::cold::put_u8(w, src.version())?;
        ::sce_forge_runtime::cold::put_u8(w, _c_cbyte)?;
        ::sce_forge_runtime::cold::put_run(w, src.zid().inner())?;
        if let Some(_v) = _m_sn_res {
            ::sce_forge_runtime::cold::put_u8(w, _v)?;
        }
        if let Some(_v) = _m_batch_size {
            ::sce_forge_runtime::cold::put_u8(w, (_v & 0xFF) as u8)?;
            ::sce_forge_runtime::cold::put_u8(w, (_v >> 8 & 0xFF) as u8)?;
        }
        if (a & 0x1) != 0 {
            ::sce_forge_runtime::cold::put_vle(w, _d_cookie_len, 64)?;
        }
        if let Some(_v) = src.cookie() {
            ::sce_forge_runtime::cold::put_run(w, _v.inner())?;
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of<S: InitBodyForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        let (_m_sn_res, _m_batch_size) = match src.s() {
            Some(InitBodyS { sn_res, batch_size }) => (Some(sn_res), Some(batch_size)),
            None => (None, None),
        };
        let a: u8 = u8::from(InitBodyForm::cookie(src).is_some());
        let _n_d_cbyte_zid_len_m1_0: usize = src.zid().len() - 1;
        let _n_d_cookie_len_0: usize = match src.cookie() {
            Some(_v) => _v.len(),
            None => 0,
        };
        let _f_d_cookie_len: Option<usize> = if src.cookie().is_some() { Some(_n_d_cookie_len_0) } else { None };
        let _d_cookie_len: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_cookie_len.unwrap_or(0));
        let _v_cbyte_zid_len_m1: u8 = _n_d_cbyte_zid_len_m1_0 as u8;
        let _c_cbyte: u8 = (src.cbyte() & !0xF0) | (_v_cbyte_zid_len_m1 << 4);
        _n += 2;
        _n += src.zid().len();
        if let Some(_v) = _m_sn_res {
            _n += 1;
        }
        if let Some(_v) = _m_batch_size {
            _n += 2;
        }
        if (a & 0x1) != 0 {
            _n += ::sce_forge_runtime::codec::vle_width(_d_cookie_len, 64);
        }
        if let Some(_v) = src.cookie() {
            _n += _v.len();
        }
        _n
    }
}

impl<S: InitBodyForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for InitBodyWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as InitBodyForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl InitBodyWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: InitBodyForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: InitBodyForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as InitBodyForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `InitBodyView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait InitBodyHook<'f> {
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

impl<'f, H: ?Sized> InitBodyHook<'f> for H {}

/// A `InitBodyHook` as the hook the table of `InitBodyView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct InitBodyTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + InitBodyHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for InitBodyTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as InitBodyHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as InitBodyHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as InitBodyHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as InitBodyHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `InitBody` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct InitBodyWalk;

impl ::sce_forge_runtime::codec::ListWalk<2> for InitBodyWalk {
    type Entry<'b> = InitBodyView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 2]) -> Self::Entry<'b> {
        InitBodyView::read_with(_r, _a[0], _a[1], &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 2]) {  }
}

impl<'f, H: InitBodyHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 2> for InitBodyWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 2], _h: &mut H) -> Self::Entry<'f> {
        InitBodyView::read_with(_r, _a[0], _a[1], _h)
    }
}

/// The number each carrier of `InitBody` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for InitBodyView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            1 => u64::from(self.cbyte),
            _ => 0,
        }
    }
}
// `InitBody` holds no bounded list, embedded body or variant, so a
// view of it would hold what it holds. Its view is the codec itself under the
// name every codec's view has, which lets a codec that embeds, lists or
// dispatches to it name `InitBodyView` whatever kind of codec it is.
#[allow(dead_code)]
pub type InitBodyView<'a> = InitBody<'a>;

#[allow(dead_code)]
impl<'a> InitBody<'a> {
    /// Fill `_out` with what this value says, as the view of any other codec
    /// does (`InitBodyView` is this type, so it takes part in the same
    /// call).
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    // A codec with no list holds every field alike at every profile, so the
    // value at any `D` is filled field by field (docs/adr/0077 §7).
    pub fn into_builder<D>(&self, _out: &mut InitBodyIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: InitBodyLentStorage {
        _out.version = self.version;
        _out.cbyte = self.cbyte;
        _out.zid = self.zid;
        _out.s = self.s;
        _out.cookie_len = self.cookie_len.clone();
        _out.cookie = self.cookie.clone();
        Ok(())
    }
}

// ── Owned projection (storage-parameterised native form) ─────────────
// `InitBody<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `InitBodyOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `InitBodyOwned<Heap>` holds growable
// containers with the declared capacities advisory, `InitBodyOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `InitBodyOwned` alone is the build's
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
// `let v: InitBodyOwned = InitBodyOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `InitBody<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> InitBodyIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: InitBodyLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`InitBodyOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: InitBodyFrom<'a>>(self) -> Result<InitBodyOwned<S>, CodecError> {
        Ok(InitBodyOwned {
            version: self.version,
            cbyte: self.cbyte,
            zid: self.zid.store::<S, InitBodyZidField>()?,
            s: self.s,
            cookie_len: self.cookie_len,
            cookie: self.cookie.into_option().map(|_v| _v.store::<S, InitBodyCookieField>()).transpose()?.into(),
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<InitBodyOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: InitBodyStorage> InitBodyOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    pub fn as_borrowed(&self) -> InitBodyIn<::sce_forge_runtime::codec::Lent<'_, S>> {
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
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut InitBodyIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        _out.version = self.version;
        _out.cbyte = self.cbyte;
        _out.zid = self.zid.as_bytes();
        _out.s = self.s;
        _out.cookie_len = self.cookie_len.clone();
        _out.cookie = self.cookie.as_option().map(::sce_forge_runtime::codec::Bounded::as_bytes).into();
        
    }

    /// Move this value to a different storage profile — growable to inline
    /// when handing it to a path that must not allocate, or inline to
    /// growable when it is leaving that path.
    ///
    /// A checked projection through the borrowed view, not a re-decode: the
    /// bytes are copied once and every destination capacity is enforced, so
    /// a value that cannot fit the target profile is rejected here rather
    /// than truncated.
    pub fn transcode_in<D: for<'x> InitBodyFrom<'x>>(&self) -> Result<InitBodyOwned<D>, CodecError> {
        self.as_borrowed().try_into_owned_in::<D>()
    }
}

/// What the origin projection of `InitBody` asks of a storage profile
/// beside InitBodyStorage: that it is an origin profile, and
/// that each byte string and text of `InitBody` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait InitBodyOrigin: InitBodyStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<InitBodyZidField> + ::sce_forge_runtime::codec::OriginBytes<InitBodyCookieField> {}

impl<S: InitBodyStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<InitBodyZidField> + ::sce_forge_runtime::codec::OriginBytes<InitBodyCookieField>> InitBodyOrigin for S {}

#[allow(dead_code)]
impl<'a, D> InitBodyIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: InitBodyLentStorage {
    /// Project this borrowed view into an owned [`InitBodyOwned`]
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
    pub fn try_into_owned_in_origin<S: InitBodyOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<InitBodyOwned<S>, CodecError> {
        Ok(InitBodyOwned {
            version: self.version,
            cbyte: self.cbyte,
            zid: ::sce_forge_runtime::codec::Bounded::from_built(<S as ::sce_forge_runtime::codec::OriginBytes<InitBodyZidField>>::bytes_from(origin, self.zid.into_inner().as_slice()))?,
            s: self.s,
            cookie_len: self.cookie_len,
            cookie: self.cookie.into_option().map(|_v| ::sce_forge_runtime::codec::Bounded::from_built(<S as ::sce_forge_runtime::codec::OriginBytes<InitBodyCookieField>>::bytes_from(origin, _v.into_inner().as_slice()))).transpose()?.into(),
        })
    }
}