// SCE-MAP: linkstate:109 :: _forge_body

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

use super::linkstate_link::LinkstateLink;
use super::linkstate_weight::LinkstateWeight;

use sce_forge_runtime::codec::{Bounded, ListView};
use super::linkstate_link::LinkstateLinkView;
use super::linkstate_weight::LinkstateWeightView;
use super::locator::LocatorView;

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::locator::LocatorOwned;
/// The field `zid` of `Linkstate`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct LinkstateZidField;

impl ::sce_forge_runtime::codec::HoldsBytes<LinkstateZidField> for ::sce_forge_runtime::codec::Inline {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}


/// The field `locators` of `Linkstate`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct LinkstateLocatorsField;

// `Inline` does not answer for `locators`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// The field `links` of `Linkstate`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct LinkstateLinksField;

// `Inline` does not answer for `links`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// The field `weights` of `Linkstate`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct LinkstateWeightsField;

// `Inline` does not answer for `weights`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// What `LinkstateIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait LinkstateStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<LinkstateZidField> + ::sce_forge_runtime::codec::HoldsList<LinkstateLocatorsField> + ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField> + ::sce_forge_runtime::codec::HoldsList<LinkstateWeightsField> + super::locator::LocatorStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsBytes<LinkstateZidField> + ::sce_forge_runtime::codec::HoldsList<LinkstateLocatorsField> + ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField> + ::sce_forge_runtime::codec::HoldsList<LinkstateWeightsField> + super::locator::LocatorStorage> LinkstateStorage for S {}

/// What `LinkstateIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `Linkstate` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait LinkstateLentStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<LinkstateLocatorsField> + ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField> + ::sce_forge_runtime::codec::HoldsList<LinkstateWeightsField> + super::locator::LocatorLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<LinkstateLocatorsField> + ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField> + ::sce_forge_runtime::codec::HoldsList<LinkstateWeightsField> + super::locator::LocatorLentStorage> LinkstateLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside LinkstateStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (LinkstateStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait LinkstateFrom<'f>: LinkstateStorage + ::sce_forge_runtime::codec::StoresBytes<'f, LinkstateZidField> + super::locator::LocatorFrom<'f> {
    /// Read a `LinkstateIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> LinkstateIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut LinkstateIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: LinkstateStorage + ::sce_forge_runtime::codec::StoresBytes<'f, LinkstateZidField> + super::locator::LocatorFrom<'f>> LinkstateFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> LinkstateIn<S> {
        LinkstateIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut LinkstateIn<S>) {
        LinkstateIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `LinkstateIn`, or of a codec it holds, asks of a
/// storage profile beside LinkstateStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait LinkstateStated: LinkstateStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesBytes<LinkstateZidField> + ::sce_forge_runtime::table::StatesList<LinkstateLocatorsField> + ::sce_forge_runtime::table::StatesList<LinkstateLinksField> + ::sce_forge_runtime::table::StatesList<LinkstateWeightsField> + super::locator::LocatorStated {}

impl<S: LinkstateStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesBytes<LinkstateZidField> + ::sce_forge_runtime::table::StatesList<LinkstateLocatorsField> + ::sce_forge_runtime::table::StatesList<LinkstateLinksField> + ::sce_forge_runtime::table::StatesList<LinkstateWeightsField> + super::locator::LocatorStated> LinkstateStated for S {}

/// What an encode of `LinkstateIn` asks of a storage profile beside
/// LinkstateStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (LinkstateStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait LinkstateWrite: LinkstateStorage + super::locator::LocatorWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &LinkstateIn<Self>, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: LinkstateStorage + super::locator::LocatorWrite> LinkstateWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &LinkstateIn<S>, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error> {
        LinkstateWire::write_printed_in(value, w, over)
    }
}
/// The group `LinkstateOptionsH` as `LinkstateOwned` holds it, in the storage
/// profile `S`.
#[allow(dead_code)]
pub type LinkstateOptionsHOwned<S> = LinkstateOptionsH<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField>>::List<LinkstateLink>, { usize::MAX }>, ::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<LinkstateWeightsField>>::List<LinkstateWeight>, { usize::MAX }>>;

// `LinkstateIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `Linkstate<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `LinkstateOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct LinkstateIn<S: LinkstateStorage> {
    pub options: u8,
    pub psid: u64,
    pub sn: u64,
    pub zid_len: ::sce_forge_runtime::codec::Maybe<u64>,
    pub zid: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsBytes<LinkstateZidField>>::Bytes, 16>>,
    pub whatami: ::sce_forge_runtime::codec::Maybe<u8>,
    pub num_locators: ::sce_forge_runtime::codec::Maybe<u64>,
    pub locators: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<LinkstateLocatorsField>>::List<LocatorOwned<S>>, { usize::MAX }>>,
    pub links_len: u64,
    pub options_h: LinkstateOptionsHOwned<S>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `LinkstateIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type LinkstateOwned<S> = LinkstateIn<S>;

impl<S: LinkstateStorage> Default for LinkstateIn<S> {
    fn default() -> Self {
        Self {
            options: Default::default(),
            psid: Default::default(),
            sn: Default::default(),
            zid_len: Default::default(),
            zid: Default::default(),
            whatami: Default::default(),
            num_locators: Default::default(),
            locators: Default::default(),
            links_len: Default::default(),
            options_h: Default::default(),
        }
    }
}

// `Linkstate` is not a table of its value's layout (docs/adr/0180, D1):
// a gate decides a group of its fields, which no table states, so every build reads and writes it by its printed body.

// `Linkstate` by the size model (docs/adr/0203): printed: no table states it, since a gate decides a group of its fields, which no table states.

#[allow(dead_code)]
impl<S: LinkstateStorage> LinkstateIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: LinkstateFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: LinkstateFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: LinkstateFrom<'f> {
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
        let options = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let psid = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        let sn = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        let zid_len = if (options & 0x01u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u64(cursor);
            Some(_v)
        } else {
            None
        };
        let zid = if let Some(_len) = zid_len {
            if _len > 16 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = _len as usize;
            Some(::sce_forge_runtime::cold::take_slice(cursor, _n))
        } else {
            None
        };
        let zid = cursor.settle(zid.map(|_v| ::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(_v)).ok_or(CodecError::LengthOutOfRange)).transpose());
        let zid = cursor.hold(zid.map(|_v| _v.store::<S, LinkstateZidField>()).transpose());
        let whatami = if (options & 0x02u8) != 0 {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            Some(raw[0])
        } else {
            None
        };
        let num_locators = if (options & 0x04u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u64(cursor);
            Some(_v)
        } else {
            None
        };
        if let Some(_n) = num_locators {
            cursor.hold_with(|cursor| _out.locators.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                let mut _full = false;
                for _ in 0.._n {
                    if cursor.failed() { break; }
                    let _entry = LocatorOwned::<S>::read(cursor);
                    ::sce_forge_runtime::codec::push_keeping::<_, ::sce_forge_runtime::codec::NoKinds>(_vec, _entry, &mut _full);
                }
                if _full {
                    return Err(CodecError::CapacityExceeded);
                }
                Ok(())
            }));
        } else {
            _out.locators = Default::default();
        }
        let links_len = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        _out.options_h = if (options & 0x08u8) != 0 { LinkstateOptionsH::H { links_weights: Default::default() } } else { LinkstateOptionsH::NotH { links: Default::default() } };
        match &mut _out.options_h {
            LinkstateOptionsH::NotH { links: _p, .. } => {
            cursor.hold_with(|cursor| _p.refill(|_vec| {
            let mut _full = false;
            for _ in 0..links_len {
                if cursor.failed() { break; }
                let _entry = LinkstateLink::read(cursor);
                ::sce_forge_runtime::codec::push_keeping::<_, ::sce_forge_runtime::codec::NoKinds>(_vec, _entry, &mut _full);
            }
            if _full {
                return Err(CodecError::CapacityExceeded);
            }
            Ok(())
        }));
            }
            LinkstateOptionsH::H { links_weights: _p, .. } => {
            cursor.hold_with(|cursor| _p.refill_first(|_vec| {
            let mut _full = false;
            for _ in 0..links_len {
                if cursor.failed() { break; }
                let _entry = LinkstateLink::read(cursor);
                ::sce_forge_runtime::codec::push_keeping::<_, ::sce_forge_runtime::codec::NoKinds>(_vec, _entry, &mut _full);
            }
            if _full {
                return Err(CodecError::CapacityExceeded);
            }
            Ok(())
        }));
            }
        }
        if let LinkstateOptionsH::H { links_weights: _p, .. } = &mut _out.options_h {
            if (options & 0x08u8) != 0 {
            let _n = links_len;
            cursor.hold_with(|cursor| _p.refill_second(|_vec| {
                let mut _full = false;
                for _ in 0.._n {
                    if cursor.failed() { break; }
                    let _entry = LinkstateWeight::read(cursor);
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
        _out.options = options;
        _out.psid = psid;
        _out.sn = sn;
        _out.zid_len = zid_len.into();
        _out.zid = zid.into();
        _out.whatami = whatami.into();
        _out.num_locators = num_locators.into();
        _out.links_len = links_len;

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: LinkstateFrom<'f> {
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
    pub fn p(&self) -> bool {
        (self.options & 0x01) != 0
    }

    pub fn set_p(&mut self, v: bool) {
        if v {
            self.options |= 0x01;
        } else {
            self.options &= !0x01;
        }
    }

    pub fn w(&self) -> bool {
        (self.options & 0x02) != 0
    }

    pub fn set_w(&mut self, v: bool) {
        if v {
            self.options |= 0x02;
        } else {
            self.options &= !0x02;
        }
    }

    pub fn l(&self) -> bool {
        (self.options & 0x04) != 0
    }

    pub fn set_l(&mut self, v: bool) {
        if v {
            self.options |= 0x04;
        } else {
            self.options &= !0x04;
        }
    }

    pub fn h(&self) -> bool {
        (self.options & 0x08) != 0
    }

    pub fn set_h(&mut self, v: bool) {
        if v {
            self.options |= 0x08;
        } else {
            self.options &= !0x08;
        }
    }

    pub fn g(&self) -> bool {
        (self.options & 0x10) != 0
    }

    pub fn set_g(&mut self, v: bool) {
        if v {
            self.options |= 0x10;
        } else {
            self.options &= !0x10;
        }
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: LinkstateWrite {
        LinkstateWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: LinkstateWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The fields `options.H` decide (docs/adr/0065 §6 R4b, R4c): a value holds the
/// ones of one arm, and `Linkstate` derives the gates from which.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LinkstateOptionsH<Links, Weights> {
    /// While `options.H` holds.
    H {
        /// The `links` and `weights` lists, of one count.
        links_weights: ::sce_forge_runtime::codec::Aligned<Links, Weights>,
    },
    /// While `options.H` does not hold.
    NotH {
        /// The `links` field.
        links: Links,
    },
}

impl<Links: Default, Weights: Default> Default for LinkstateOptionsH<Links, Weights> {
    /// The arm held while `options.H` does not hold, each field at its type's default.
    fn default() -> Self {
        Self::NotH { links: Default::default(), }
    }
}

/// Flags of `Linkstate` a parent sets in place of the ones a value presents:
/// the end flag of a chain whose entries are `Linkstate`, which the chain
/// derives from where an entry stands.
#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct LinkstateOverrides {
    /// The `G` flag of `options`, when a parent sets it.
    pub options_g: Option<bool>,
}

#[allow(dead_code)]
impl LinkstateOverrides {
    /// Sets `G` of `options` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn options_g(value: bool) -> Self {
        Self { options_g: Some(value), ..Self::default() }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// The forms of `Linkstate` its printed body writes, each read through these
/// accessors and written by the form the build gives the codec. A length,
/// a count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`LinkstateSource`], by filling the
/// parts ([`LinkstateParts::of`]).
#[doc(hidden)]
pub trait LinkstateForm: ::sce_forge_runtime::__private::Form {
    /// The `options` field.
    fn options(&self) -> u8;
    /// The `psid` field.
    fn psid(&self) -> u64;
    /// The `sn` field.
    fn sn(&self) -> u64;
    /// The `zid` field.
    fn zid(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16>>;
    /// The `whatami` field.
    fn whatami(&self) -> Option<u8>;
    /// The `locators` field.
    fn locators(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::locator::LocatorForm> + Clone, { usize::MAX }>>;
    /// The fields `options.H` decides, held together (docs/adr/0065 §6 R4).
    fn options_h(&self) -> LinkstateOptionsH<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_link::LinkstateLinkForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_weight::LinkstateWeightForm> + Clone, { usize::MAX }>>;

    /// [`Self::write_form`] with the flags a parent sets in place of the
    /// ones the value holds.
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        self.write_form_in(w, &LinkstateOverrides::default())
    }
}

impl<T: LinkstateForm + ?Sized> LinkstateForm for &T {
    fn options(&self) -> u8 {
        (**self).options()
    }
    fn psid(&self) -> u64 {
        (**self).psid()
    }
    fn sn(&self) -> u64 {
        (**self).sn()
    }
    fn zid(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16>> {
        (**self).zid()
    }
    fn whatami(&self) -> Option<u8> {
        (**self).whatami()
    }
    fn locators(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::locator::LocatorForm> + Clone, { usize::MAX }>> {
        (**self).locators()
    }
    fn options_h(&self) -> LinkstateOptionsH<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_link::LinkstateLinkForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_weight::LinkstateWeightForm> + Clone, { usize::MAX }>> {
        (**self).options_h()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error> {
        (**self).write_form_in(w, over)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `Linkstate` says: its presented fields, each in the type
/// its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`LinkstateParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait LinkstateSource {
    /// The `options` field.
    fn options(&self) -> u8;
    /// The `psid` field.
    fn psid(&self) -> u64;
    /// The `sn` field.
    fn sn(&self) -> u64;
    /// The `zid` field.
    fn zid(&self) -> Option<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'_>, 16>>;
    /// The `whatami` field.
    fn whatami(&self) -> Option<u8>;
    /// The `locators` field.
    fn locators(&self) -> Option<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'_, super::locator::LocatorParts<'_>>, { usize::MAX }>>;
    /// The fields `options.H` decides, held together (docs/adr/0065 §6 R4).
    fn options_h(&self) -> LinkstateOptionsHParts<'_>;
}

/// The group `LinkstateOptionsH` as `LinkstateParts` holds it.
#[allow(dead_code)]
pub type LinkstateOptionsHParts<'a> = LinkstateOptionsH<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::linkstate_link::LinkstateLinkParts>, { usize::MAX }>, ::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::linkstate_weight::LinkstateWeightParts>, { usize::MAX }>>;

/// A value of `Linkstate` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct LinkstateParts<'a> {
    /// The `options` field.
    pub options: u8,
    /// The `psid` field.
    pub psid: u64,
    /// The `sn` field.
    pub sn: u64,
    /// The `zid` field.
    pub zid: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameRun<'a>, 16>>,
    /// The `whatami` field.
    pub whatami: ::sce_forge_runtime::codec::Maybe<u8>,
    /// The `locators` field.
    pub locators: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::locator::LocatorParts<'a>>, { usize::MAX }>>,
    /// The fields `options.H` decides, held together (docs/adr/0065 §6 R4).
    pub options_h: LinkstateOptionsHParts<'a>,
}

impl<'a> ::sce_forge_runtime::__private::Form for LinkstateParts<'a> {}

impl<'a> LinkstateForm for LinkstateParts<'a> {
    fn options_h(&self) -> LinkstateOptionsH<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_link::LinkstateLinkForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_weight::LinkstateWeightForm> + Clone, { usize::MAX }>> {
        match &self.options_h {
            LinkstateOptionsH::H { links_weights } => LinkstateOptionsH::H { links_weights: ::sce_forge_runtime::codec::Aligned::new(links_weights.first().iter(), links_weights.second().iter()).expect("a walk keeps its list's count") },
            LinkstateOptionsH::NotH { links } => LinkstateOptionsH::NotH { links: links.iter() },
        }
    }
    fn options(&self) -> u8 {
        self.options
    }
    fn psid(&self) -> u64 {
        self.psid
    }
    fn sn(&self) -> u64 {
        self.sn
    }
    fn zid(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16>> {
        self.zid.as_option().copied()
    }
    fn whatami(&self) -> Option<u8> {
        self.whatami.as_option().copied()
    }
    fn locators(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::locator::LocatorForm> + Clone, { usize::MAX }>> {
        self.locators.as_option().map(|_l| _l.iter())
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error> {
        LinkstateWire::write_printed_in(self, w, over)
    }
}

#[allow(dead_code)]
impl<'a> LinkstateParts<'a> {
    /// The parts of what `src` says, each accessor of [`LinkstateSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: LinkstateSource + ?Sized>(src: &'a S) -> Self {
        Self {
            options: src.options(),
            psid: src.psid(),
            sn: src.sn(),
            zid: src.zid().into(),
            whatami: src.whatami().into(),
            locators: src.locators().into(),
            options_h: src.options_h(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        LinkstateWire::encode_form(self, w)
    }
}

impl<S: LinkstateWrite> ::sce_forge_runtime::__private::Form for LinkstateOwned<S> {}

impl<S: LinkstateWrite> LinkstateForm for LinkstateOwned<S> {
    fn options_h(&self) -> LinkstateOptionsH<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_link::LinkstateLinkForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_weight::LinkstateWeightForm> + Clone, { usize::MAX }>> {
        match &self.options_h {
            LinkstateOptionsH::H { links_weights } => LinkstateOptionsH::H { links_weights: ::sce_forge_runtime::codec::Aligned::new(links_weights.first().list_iter(), links_weights.second().list_iter()).expect("a walk keeps its list's count") },
            LinkstateOptionsH::NotH { links } => LinkstateOptionsH::NotH { links: links.list_iter() },
        }
    }
    fn options(&self) -> u8 {
        self.options
    }
    fn psid(&self) -> u64 {
        self.psid
    }
    fn sn(&self) -> u64 {
        self.sn
    }
    fn zid(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16>> {
        self.zid.as_option().map(::sce_forge_runtime::codec::Bounded::as_bytes)
    }
    fn whatami(&self) -> Option<u8> {
        self.whatami.as_option().copied()
    }
    fn locators(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::locator::LocatorForm> + Clone, { usize::MAX }>> {
        self.locators.as_option().map(|_l| _l.list_iter())
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error> {
        LinkstateWire::write_printed_in(self, w, over)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for LinkstateView<'a> {}

impl<'a> LinkstateForm for LinkstateView<'a> {
    fn options_h(&self) -> LinkstateOptionsH<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_link::LinkstateLinkForm> + Clone, { usize::MAX }>, ::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::linkstate_weight::LinkstateWeightForm> + Clone, { usize::MAX }>> {
        match &self.options_h {
            LinkstateOptionsH::H { links_weights } => LinkstateOptionsH::H { links_weights: ::sce_forge_runtime::codec::Aligned::new(links_weights.first().iter(), links_weights.second().iter()).expect("a walk keeps its list's count") },
            LinkstateOptionsH::NotH { links } => LinkstateOptionsH::NotH { links: links.iter() },
        }
    }
    fn options(&self) -> u8 {
        self.options
    }
    fn psid(&self) -> u64 {
        self.psid
    }
    fn sn(&self) -> u64 {
        self.sn
    }
    fn zid(&self) -> Option<::sce_forge_runtime::codec::Bounded<impl ::sce_forge_runtime::codec::ByteRun, 16>> {
        self.zid.as_option().copied()
    }
    fn whatami(&self) -> Option<u8> {
        self.whatami.as_option().copied()
    }
    fn locators(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::locator::LocatorForm> + Clone, { usize::MAX }>> {
        self.locators.as_option().map(|_l| _l.iter())
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error> {
        LinkstateWire::write_printed_in(self, w, over)
    }
}

/// The codec `Linkstate` itself: what writes a form of its value (its value,
/// its view or its parts, [`LinkstateParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LinkstateWire;

#[allow(dead_code)]
impl LinkstateWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `Linkstate::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: LinkstateForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: LinkstateForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed_in(src, w, &LinkstateOverrides::default())
    }

    /// [`Self::write_printed`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_printed_in<S: LinkstateForm + ?Sized, K: SceSink>(src: &S, w: &mut K, over: &LinkstateOverrides) -> Result<(), K::Error> {
        let (_m_links, _m_weights) = match src.options_h() {
            LinkstateOptionsH::H { links_weights } => { let (links, weights) = links_weights.into_parts(); (Some(links), Some(weights)) }
            LinkstateOptionsH::NotH { links } => (Some(links), None),
        };
        let _k_locators: usize = src.locators().map_or(0, |_l| _l.len());
        let _k_links: usize = _m_links.clone().map_or(0, |_l| _l.len());
        let _k_weights: usize = _m_weights.clone().map_or(0, |_l| _l.len());
        let _p_options_p_0: bool = src.zid().is_some();
        let _p_options_w_0: bool = src.whatami().is_some();
        let _p_options_l_0: bool = src.locators().is_some();
        let _p_options_h_0: bool = _m_weights.clone().is_some();
        let _n_d_zid_len_0: usize = match src.zid() {
            Some(_v) => _v.len(),
            None => 0,
        };
        let _f_d_zid_len: Option<usize> = if src.zid().is_some() { Some(_n_d_zid_len_0) } else { None };
        let _d_zid_len: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_zid_len.unwrap_or(0));
        let _f_d_num_locators: Option<usize> = if src.locators().is_some() { Some(_k_locators) } else { None };
        let _d_num_locators: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_num_locators.unwrap_or(0));
        let _d_links_len: u64 = ::sce_forge_runtime::codec::widen_usize(_k_links);
        let mut _c_options: u8 = (((((((src.options() & !0x1) | u8::from(_p_options_p_0)) & !0x2) | (u8::from(_p_options_w_0) << 1)) & !0x4) | (u8::from(_p_options_l_0) << 2)) & !0x8) | (u8::from(_p_options_h_0) << 3);
        if let Some(_o) = over.options_g {
            _c_options = (_c_options & !0x10) | (u8::from(_o) << 4);
        }
        ::sce_forge_runtime::cold::put_u8(w, _c_options)?;
        ::sce_forge_runtime::cold::put_vle(w, src.psid(), 64)?;
        ::sce_forge_runtime::cold::put_vle(w, src.sn(), 64)?;
        if (_c_options & 0x1) != 0 {
            ::sce_forge_runtime::cold::put_vle(w, _d_zid_len, 64)?;
        }
        if let Some(_v) = src.zid() {
            ::sce_forge_runtime::cold::put_run(w, _v.inner())?;
        }
        if let Some(_v) = src.whatami() {
            ::sce_forge_runtime::cold::put_u8(w, _v)?;
        }
        if (_c_options & 0x4) != 0 {
            ::sce_forge_runtime::cold::put_vle(w, _d_num_locators, 64)?;
        }
        if let Some(_v) = src.locators() {
            for _e in _v {
                super::locator::LocatorForm::write_form(&_e, w)?;
            }
        }
        ::sce_forge_runtime::cold::put_vle(w, _d_links_len, 64)?;
        if let Some(_v) = _m_links.clone() {
            for _e in _v {
                super::linkstate_link::LinkstateLinkForm::write_form(&_e, w)?;
            }
        }
        if let Some(_v) = _m_weights.clone() {
            for _e in _v {
                super::linkstate_weight::LinkstateWeightForm::write_form(&_e, w)?;
            }
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[inline]
    pub fn size_of<S: LinkstateForm + ?Sized>(src: &S) -> usize {
        Self::size_of_in(src, &LinkstateOverrides::default())
    }

    /// [`Self::size_of`] with the flags a parent sets in place of the
    /// ones `src` holds, the size of `write_printed_in`.
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of_in<S: LinkstateForm + ?Sized>(src: &S, over: &LinkstateOverrides) -> usize {
        let mut _n: usize = 0;
        let (_m_links, _m_weights) = match src.options_h() {
            LinkstateOptionsH::H { links_weights } => { let (links, weights) = links_weights.into_parts(); (Some(links), Some(weights)) }
            LinkstateOptionsH::NotH { links } => (Some(links), None),
        };
        let _k_locators: usize = src.locators().map_or(0, |_l| _l.len());
        let _k_links: usize = _m_links.clone().map_or(0, |_l| _l.len());
        let _k_weights: usize = _m_weights.clone().map_or(0, |_l| _l.len());
        let _p_options_p_0: bool = src.zid().is_some();
        let _p_options_w_0: bool = src.whatami().is_some();
        let _p_options_l_0: bool = src.locators().is_some();
        let _p_options_h_0: bool = _m_weights.clone().is_some();
        let _n_d_zid_len_0: usize = match src.zid() {
            Some(_v) => _v.len(),
            None => 0,
        };
        let _f_d_zid_len: Option<usize> = if src.zid().is_some() { Some(_n_d_zid_len_0) } else { None };
        let _d_zid_len: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_zid_len.unwrap_or(0));
        let _f_d_num_locators: Option<usize> = if src.locators().is_some() { Some(_k_locators) } else { None };
        let _d_num_locators: u64 = ::sce_forge_runtime::codec::widen_usize(_f_d_num_locators.unwrap_or(0));
        let _d_links_len: u64 = ::sce_forge_runtime::codec::widen_usize(_k_links);
        let mut _c_options: u8 = (((((((src.options() & !0x1) | u8::from(_p_options_p_0)) & !0x2) | (u8::from(_p_options_w_0) << 1)) & !0x4) | (u8::from(_p_options_l_0) << 2)) & !0x8) | (u8::from(_p_options_h_0) << 3);
        if let Some(_o) = over.options_g {
            _c_options = (_c_options & !0x10) | (u8::from(_o) << 4);
        }
        _n += 1;
        _n += ::sce_forge_runtime::codec::vle_width(src.psid(), 64);
        _n += ::sce_forge_runtime::codec::vle_width(src.sn(), 64);
        if (_c_options & 0x1) != 0 {
            _n += ::sce_forge_runtime::codec::vle_width(_d_zid_len, 64);
        }
        if let Some(_v) = src.zid() {
            _n += _v.len();
        }
        if let Some(_v) = src.whatami() {
            _n += 1;
        }
        if (_c_options & 0x4) != 0 {
            _n += ::sce_forge_runtime::codec::vle_width(_d_num_locators, 64);
        }
        if let Some(_v) = src.locators() {
            for _e in _v {
                _n += super::locator::LocatorWire::size_of(&_e);
            }
        }
        _n += ::sce_forge_runtime::codec::vle_width(_d_links_len, 64);
        if let Some(_v) = _m_links.clone() {
            for _e in _v {
                _n += super::linkstate_link::LinkstateLinkWire::size_of(&_e);
            }
        }
        if let Some(_v) = _m_weights.clone() {
            for _e in _v {
                _n += super::linkstate_weight::LinkstateWeightWire::size_of(&_e);
            }
        }
        _n
    }
}

impl<S: LinkstateForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for LinkstateWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as LinkstateForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl LinkstateWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: LinkstateForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: LinkstateForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as LinkstateForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `LinkstateView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait LinkstateHook<'f>: super::locator::LocatorHook<'f> + super::linkstate_link::LinkstateLinkHook<'f> + super::linkstate_weight::LinkstateWeightHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::locator::LocatorHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::linkstate_link::LinkstateLinkHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::linkstate_weight::LinkstateWeightHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::locator::LocatorHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::linkstate_link::LinkstateLinkHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::linkstate_weight::LinkstateWeightHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::locator::LocatorHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::linkstate_link::LinkstateLinkHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::linkstate_weight::LinkstateWeightHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::locator::LocatorHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::linkstate_link::LinkstateLinkHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::linkstate_weight::LinkstateWeightHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> LinkstateHook<'f> for H where H: super::locator::LocatorHook<'f> + super::linkstate_link::LinkstateLinkHook<'f> + super::linkstate_weight::LinkstateWeightHook<'f> {}

/// A `LinkstateHook` as the hook the table of `LinkstateView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct LinkstateTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + LinkstateHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for LinkstateTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as LinkstateHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as LinkstateHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as LinkstateHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as LinkstateHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `Linkstate` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct LinkstateWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for LinkstateWalk {
    type Entry<'b> = LinkstateView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        LinkstateView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: LinkstateHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for LinkstateWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        LinkstateView::read_with(_r, _h)
    }
}

/// The number each carrier of `Linkstate` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for LinkstateView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.options),
            _ => 0,
        }
    }
}
// `LinkstateView` is what a decode of `Linkstate` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `Linkstate` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `Linkstate::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
/// How `locators` reads its entries: the walk of every list of `LocatorView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type LinkstateLocatorsWalk = super::locator::LocatorWalk;

/// How `links` reads its entries: the walk of every list of `LinkstateLinkView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type LinkstateLinksWalk = super::linkstate_link::LinkstateLinkWalk;

/// How `weights` reads its entries: the walk of every list of `LinkstateWeightView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type LinkstateWeightsWalk = super::linkstate_weight::LinkstateWeightWalk;

/// The group `LinkstateOptionsH` as `LinkstateView` holds it.
#[allow(dead_code)]
pub type LinkstateOptionsHView<'a> = LinkstateOptionsH<Bounded<ListView<'a, super::linkstate_link::LinkstateLinkWalk, 0>, { usize::MAX }>, Bounded<ListView<'a, super::linkstate_weight::LinkstateWeightWalk, 0>, { usize::MAX }>>;

#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct LinkstateView<'a> {
    pub options: u8,
    pub psid: u64,
    pub sn: u64,
    pub zid_len: ::sce_forge_runtime::codec::Maybe<u64>,
    pub zid: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bytes<'a, 16>>,
    pub whatami: ::sce_forge_runtime::codec::Maybe<u8>,
    pub num_locators: ::sce_forge_runtime::codec::Maybe<u64>,
    pub locators: ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::locator::LocatorWalk, 0>, { usize::MAX }>>,
    pub links_len: u64,
    pub options_h: LinkstateOptionsHView<'a>,
}
#[allow(dead_code)]
impl<'a> LinkstateView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`LinkstateIn::decode`], held as a view. On success the
    /// cursor advances past the consumed bytes; on a refusal it does not move.
    /// The view is the value its read builds, answered as it is: no default of
    /// it is made first and copied over (docs/adr/0137).
    pub fn decode(cursor: &mut SceCursor<'a>) -> Result<Self, CodecError> {
        cursor.read_frame(Self::read)
    }

    /// [`Self::decode`] into a destination the caller owns: the view its one
    /// read builds, stored there ([`Self::read_into`], docs/adr/0227). On
    /// `Err`, `_out` holds what the reads made of the frame and is not to be
    /// read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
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
    #[inline(never)]
    pub fn read(cursor: &mut SceReader<'a>) -> Self {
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
        let options = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let psid = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        let sn = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        let zid_len = if (options & 0x01u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u64(cursor);
            Some(_v)
        } else {
            None
        };
        let zid = if let Some(_len) = zid_len {
            if _len > 16 {
                cursor.fail(CodecError::LengthOutOfRange);
            }
            let _n = _len as usize;
            Some(::sce_forge_runtime::cold::take_slice(cursor, _n))
        } else {
            None
        };
        let zid = cursor.settle(zid.map(|_v| ::sce_forge_runtime::codec::Bounded::new(::sce_forge_runtime::codec::FrameBytes::new(_v)).ok_or(CodecError::LengthOutOfRange)).transpose());
        let whatami = if (options & 0x02u8) != 0 {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            Some(raw[0])
        } else {
            None
        };
        let num_locators = if (options & 0x04u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u64(cursor);
            Some(_v)
        } else {
            None
        };
        #[allow(clippy::needless_late_init)]
        let locators: Option<Bounded<ListView<'a, super::locator::LocatorWalk, 0>, { usize::MAX }>>;
        if let Some(_n) = num_locators {
            if _n > 4294967295 {
                cursor.fail(CodecError::TooManyElements);
            }
            let _rest = cursor.rest();
            let mut _count: u32 = 0;
            for _ in 0.._n {
                if cursor.failed() {
                    break;
                }
                if _count == 4294967295 {
                    cursor.fail(CodecError::TooManyElements);
                }
                LocatorView::read_with(cursor, _hook);
                _count += u32::from(!cursor.failed());
            }
            locators = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            locators = None;
        }
        let links_len = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        #[allow(clippy::needless_late_init)]
        let links: Bounded<ListView<'a, super::linkstate_link::LinkstateLinkWalk, 0>, { usize::MAX }>;
        {
            if links_len > 4294967295 {
                cursor.fail(CodecError::TooManyElements);
            }
            let _rest = cursor.rest();
            let mut _count: u32 = 0;
            for _ in 0..links_len {
                if cursor.failed() {
                    break;
                }
                if _count == 4294967295 {
                    cursor.fail(CodecError::TooManyElements);
                }
                LinkstateLinkView::read_with(cursor, _hook);
                _count += u32::from(!cursor.failed());
            }
            links = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements));
        }
        #[allow(clippy::needless_late_init)]
        let weights: Option<Bounded<ListView<'a, super::linkstate_weight::LinkstateWeightWalk, 0>, { usize::MAX }>>;
        if (options & 0x08u8) != 0 {
            let _n = links_len;
            if _n > 4294967295 {
                cursor.fail(CodecError::TooManyElements);
            }
            let _rest = cursor.rest();
            let mut _count: u32 = 0;
            for _ in 0.._n {
                if cursor.failed() {
                    break;
                }
                if _count == 4294967295 {
                    cursor.fail(CodecError::TooManyElements);
                }
                LinkstateWeightView::read_with(cursor, _hook);
                _count += u32::from(!cursor.failed());
            }
            weights = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            weights = None;
        }
        if cursor.failed() {
            return Self::default();
        }
        Self {
            options,
            psid,
            sn,
            zid_len: zid_len.into(),
            zid: zid.into(),
            whatami: whatami.into(),
            num_locators: num_locators.into(),
            locators: locators.into(),
            links_len,
            options_h: cursor.settle(if (options & 0x08u8) != 0 { weights.ok_or(CodecError::PresentIfMismatch).and_then(|_s| ::sce_forge_runtime::codec::Aligned::new(links, _s).ok_or(CodecError::InconsistentSource)).map(|_m0| LinkstateOptionsH::H { links_weights: _m0 }) } else { Ok(LinkstateOptionsH::NotH { links }) }),
        }

    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195).
    #[inline(always)]
    pub fn read_with<H: LinkstateHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        Self::read(cursor)
    }

    /// [`Self::read`] into `_out`, the place the caller names
    /// (docs/adr/0227): the view holds no body, so it is a value of a few
    /// words, and its value read is its one body, stored whole here
    /// (docs/adr/0128; docs/adr/0227, amendment of 2026-12-13). On a refusal
    /// `_out` holds what the reads made of the frame and is not to be read.
    #[inline(always)]
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self) {
        *_out = Self::read(cursor);
    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook: no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195, docs/adr/0227).
    #[inline(always)]
    pub fn read_into_with<H: LinkstateHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
        Self::read_into(cursor, _out);
    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: LinkstateHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`LinkstateIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut LinkstateIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: LinkstateLentStorage {
        _out.options = self.options;
        _out.psid = self.psid;
        _out.sn = self.sn;
        _out.zid_len = self.zid_len.clone();
        _out.zid = self.zid.clone();
        _out.whatami = self.whatami.clone();
        _out.num_locators = self.num_locators.clone();
        match self.locators.as_option() {
            Some(_l) => _out.locators.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                    for _e in _l.iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?,
            None => _out.locators = Default::default(),
        }
        _out.links_len = self.links_len;
        match &self.options_h {
            LinkstateOptionsH::H { links_weights } => {
                let mut _o_links: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField>>::List<LinkstateLink>, { usize::MAX }> = Default::default();
                _o_links.refill(|_vec| {
                    for _e in links_weights.first().iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?;
                let mut _o_weights: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsList<LinkstateWeightsField>>::List<LinkstateWeight>, { usize::MAX }> = Default::default();
                _o_weights.refill(|_vec| {
                    for _e in links_weights.second().iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?;
                _out.options_h = LinkstateOptionsH::H { links_weights: ::sce_forge_runtime::codec::Aligned::new(_o_links, _o_weights).expect("a projection keeps a list's count") };
            }
            LinkstateOptionsH::NotH { links } => {
                let mut _o_links: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'a, D> as ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField>>::List<LinkstateLink>, { usize::MAX }> = Default::default();
                _o_links.refill(|_vec| {
                    for _e in links.iter() {
                        ::sce_forge_runtime::codec::SceList::try_push(_vec, Default::default())?;
                        if let Some(_slot) = ::sce_forge_runtime::codec::SceList::last_mut(_vec) {
                            _e.into_builder(_slot)?;
                        }
                    }
                    Ok(())
                })?;
                _out.options_h = LinkstateOptionsH::NotH { links: _o_links };
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`LinkstateIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        LinkstateWire::encode_form(self, w)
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

    pub fn p(&self) -> bool {
        (self.options & 0x01) != 0
    }

    pub fn w(&self) -> bool {
        (self.options & 0x02) != 0
    }

    pub fn l(&self) -> bool {
        (self.options & 0x04) != 0
    }

    pub fn h(&self) -> bool {
        (self.options & 0x08) != 0
    }

    pub fn g(&self) -> bool {
        (self.options & 0x10) != 0
    }

}

// ── Owned projection (storage-parameterised native form) ─────────────
// `Linkstate<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `LinkstateOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `LinkstateOwned<Heap>` holds growable
// containers with the declared capacities advisory, `LinkstateOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `LinkstateOwned` alone is the build's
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
// `let v: LinkstateOwned = LinkstateOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `Linkstate<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> LinkstateIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: LinkstateLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`LinkstateOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: LinkstateFrom<'a>>(self) -> Result<LinkstateOwned<S>, CodecError> {
        Ok(LinkstateOwned {
            options: self.options,
            psid: self.psid,
            sn: self.sn,
            zid_len: self.zid_len,
            zid: self.zid.into_option().map(|_v| _v.store::<S, LinkstateZidField>()).transpose()?.into(),
            whatami: self.whatami,
            num_locators: self.num_locators,
            locators: ::sce_forge_runtime::codec::try_collect_optional(self.locators, |_e| _e.try_into_owned_in::<S>())?,
            links_len: self.links_len,
            options_h: match self.options_h { LinkstateOptionsH::H { links_weights } => LinkstateOptionsH::H { links_weights: ::sce_forge_runtime::codec::try_collect_aligned(links_weights, Ok, Ok)? }, LinkstateOptionsH::NotH { links } => LinkstateOptionsH::NotH { links: ::sce_forge_runtime::codec::try_collect_bounded(links, Ok)? }, },
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: LinkstateStorage> LinkstateOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<LinkstateIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut LinkstateIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        _out.options = self.options;
        _out.psid = self.psid;
        _out.sn = self.sn;
        _out.zid_len = self.zid_len.clone();
        _out.zid = self.zid.as_option().map(::sce_forge_runtime::codec::Bounded::as_bytes).into();
        _out.whatami = self.whatami.clone();
        _out.num_locators = self.num_locators.clone();
        match self.locators.as_option() {
            Some(_l) => _out.locators.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, _l.inner(), |_e| Ok(_e.as_borrowed())))?,
            None => _out.locators = Default::default(),
        }
        _out.links_len = self.links_len;
        match &self.options_h {
            LinkstateOptionsH::H { links_weights } => {
                let mut _o_links: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField>>::List<LinkstateLink>, { usize::MAX }> = Default::default();
                _o_links.refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, links_weights.first().inner(), |_e| Ok(_e.clone())))?;
                let mut _o_weights: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsList<LinkstateWeightsField>>::List<LinkstateWeight>, { usize::MAX }> = Default::default();
                _o_weights.refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, links_weights.second().inner(), |_e| Ok(_e.clone())))?;
                _out.options_h = LinkstateOptionsH::H { links_weights: ::sce_forge_runtime::codec::Aligned::new(_o_links, _o_weights).expect("a projection keeps a list's count") };
            }
            LinkstateOptionsH::NotH { links } => {
                let mut _o_links: ::sce_forge_runtime::codec::Bounded<<::sce_forge_runtime::codec::Lent<'o, S> as ::sce_forge_runtime::codec::HoldsList<LinkstateLinksField>>::List<LinkstateLink>, { usize::MAX }> = Default::default();
                _o_links.refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, links.inner(), |_e| Ok(_e.clone())))?;
                _out.options_h = LinkstateOptionsH::NotH { links: _o_links };
            }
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
    pub fn transcode_in<D: for<'x> LinkstateFrom<'x>>(&self) -> Result<LinkstateOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `Linkstate` asks of a storage profile
/// beside LinkstateStorage: that it is an origin profile, and
/// that each byte string and text of `Linkstate` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait LinkstateOrigin: LinkstateStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<LinkstateZidField> + super::locator::LocatorOrigin {}

impl<S: LinkstateStorage + ::sce_forge_runtime::codec::OriginStorage + ::sce_forge_runtime::codec::OriginBytes<LinkstateZidField> + super::locator::LocatorOrigin> LinkstateOrigin for S {}

#[allow(dead_code)]
impl<'a, D> LinkstateIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: LinkstateLentStorage {
    /// Project this borrowed view into an owned [`LinkstateOwned`]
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
    pub fn try_into_owned_in_origin<S: LinkstateOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<LinkstateOwned<S>, CodecError> {
        Ok(LinkstateOwned {
            options: self.options,
            psid: self.psid,
            sn: self.sn,
            zid_len: self.zid_len,
            zid: self.zid.into_option().map(|_v| ::sce_forge_runtime::codec::Bounded::from_built(<S as ::sce_forge_runtime::codec::OriginBytes<LinkstateZidField>>::bytes_from(origin, _v.into_inner().as_slice()))).transpose()?.into(),
            whatami: self.whatami,
            num_locators: self.num_locators,
            locators: ::sce_forge_runtime::codec::try_collect_optional(self.locators, |_e| _e.try_into_owned_in_origin::<S>(origin))?,
            links_len: self.links_len,
            options_h: match self.options_h { LinkstateOptionsH::H { links_weights } => LinkstateOptionsH::H { links_weights: ::sce_forge_runtime::codec::try_collect_aligned(links_weights, Ok, Ok)? }, LinkstateOptionsH::NotH { links } => LinkstateOptionsH::NotH { links: ::sce_forge_runtime::codec::try_collect_bounded(links, Ok)? }, },
        })
    }
}