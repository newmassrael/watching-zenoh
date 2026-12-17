// SCE-MAP: push:71 :: _forge_body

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
use super::wireexpr::WireexprView;
use super::msg_put::MsgPutView;
use super::msg_del::MsgDelView;

/// A tag `Push` names no arm for, which its default arm holds: a
/// value inside the 5 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct PushUnknownTag(u8);

#[allow(dead_code)]
impl PushUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits or
    /// is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            1..=2 => None,
            _ if tag > 31 => None,
            _ => Some(Self(tag)),
        }
    }

    /// The tag.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl ::sce_forge_runtime::codec::UnknownTag for PushUnknownTag {
    const SPACE: ::sce_forge_runtime::codec::TagSpace =
        ::sce_forge_runtime::codec::TagSpace::new(31, &[(1, 2)]);

    fn widened(self) -> u64 {
        u64::from(self.0)
    }

    fn from_admitted(tag: u64, _proof: ::sce_forge_runtime::codec::Admitted) -> Self {
        Self(tag as u8)
    }
}

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::wireexpr::WireexprOwned;
use super::ext_entry::ExtEntryOwned;
use super::msg_put::MsgPutOwned;
use super::msg_del::MsgDelOwned;
/// The field `extensions` of `Push`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct PushExtensionsField;

// `Inline` does not answer for `extensions`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// What `PushIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait PushStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<PushExtensionsField> + super::wireexpr::WireexprStorage + super::ext_entry::ExtEntryStorage + super::msg_put::MsgPutStorage + super::msg_del::MsgDelStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<PushExtensionsField> + super::wireexpr::WireexprStorage + super::ext_entry::ExtEntryStorage + super::msg_put::MsgPutStorage + super::msg_del::MsgDelStorage> PushStorage for S {}

/// What `PushIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `Push` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait PushLentStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<PushExtensionsField> + super::wireexpr::WireexprLentStorage + super::ext_entry::ExtEntryLentStorage + super::msg_put::MsgPutLentStorage + super::msg_del::MsgDelLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<PushExtensionsField> + super::wireexpr::WireexprLentStorage + super::ext_entry::ExtEntryLentStorage + super::msg_put::MsgPutLentStorage + super::msg_del::MsgDelLentStorage> PushLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside PushStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (PushStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait PushFrom<'f>: PushStorage + super::wireexpr::WireexprFrom<'f> + super::ext_entry::ExtEntryFrom<'f> + super::msg_put::MsgPutFrom<'f> + super::msg_del::MsgDelFrom<'f> {
    /// Read a `PushIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> PushIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut PushIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: PushStorage + super::wireexpr::WireexprFrom<'f> + super::ext_entry::ExtEntryFrom<'f> + super::msg_put::MsgPutFrom<'f> + super::msg_del::MsgDelFrom<'f>> PushFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> PushIn<S> {
        PushIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut PushIn<S>) {
        PushIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `PushIn`, or of a codec it holds, asks of a
/// storage profile beside PushStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait PushStated: PushStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<PushExtensionsField> + super::wireexpr::WireexprStated + super::ext_entry::ExtEntryStated + super::msg_put::MsgPutStated + super::msg_del::MsgDelStated {}

impl<S: PushStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<PushExtensionsField> + super::wireexpr::WireexprStated + super::ext_entry::ExtEntryStated + super::msg_put::MsgPutStated + super::msg_del::MsgDelStated> PushStated for S {}

/// What an encode of `PushIn` asks of a storage profile beside
/// PushStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (PushStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait PushWrite: PushStorage + super::wireexpr::WireexprWrite + super::ext_entry::ExtEntryWrite + super::msg_put::MsgPutWrite + super::msg_del::MsgDelWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &PushIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: PushStorage + super::wireexpr::WireexprWrite + super::ext_entry::ExtEntryWrite + super::msg_put::MsgPutWrite + super::msg_del::MsgDelWrite> PushWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &PushIn<S>, w: &mut K) -> Result<(), K::Error> {
        PushWire::write_printed(value, w)
    }
}
// `PushIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `Push<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `PushOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct PushIn<S: PushStorage> {
    pub header: u8,
    pub keyexpr: WireexprOwned<S>,
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<PushExtensionsField>>::List<ExtEntryOwned<S>>, { usize::MAX }, 1>>,
    pub body: PushVariantIn<S>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `PushIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type PushOwned<S> = PushIn<S>;

impl<S: PushStorage> Default for PushIn<S> {
    fn default() -> Self {
        Self {
            header: 0x1du8,
            keyexpr: Default::default(),
            extensions: Default::default(),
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
pub enum PushVariantIn<S: PushStorage> {
    CodecZenohMsgPut(MsgPutOwned<S>),
    CodecZenohMsgDel(MsgDelOwned<S>),
    Default {
        tag: PushUnknownTag,
        body: MsgPutOwned<S>,
    },
}


#[allow(dead_code)]
pub type PushOwnedVariant<S> = PushVariantIn<S>;

impl<S: PushStorage> Default for PushVariantIn<S> {
    fn default() -> Self {
        // RFC variant-default-uniformity: pick the declared default
        // arm (`<sce:arm default="true"/>`) so a freshly-constructed
        // envelope round-trips byte-exactly through `encode() ->
        // decode()` — pairs with the inner codec's `<sce:flag value=>`
        // -baked `Default::default()` to close the dispatch loop.
        Self::CodecZenohMsgPut(MsgPutOwned::<S>::default())
    }
}

// `Push` is not a table of its value's layout (docs/adr/0180, D1):
// the field `keyexpr` holds `codec_zenoh_wireexpr`, a body its caller's tag dispatches, which the row of a body hands nothing, so every build reads and writes it by its printed body.

/// How the chain `extensions` is read (docs/adr/0136): where it ends, and
/// how each entry is read, what it carries to the next and the kinds the
/// gates ask of it, each a part of this type, so the runtime's read of the
/// chain calls each by name.
#[allow(dead_code)]
pub struct PushExtensionsChain;

impl ::sce_forge_runtime::codec::ChainEnds for PushExtensionsChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = ::sce_forge_runtime::codec::ChainEnd::Flag;
    const DEPTH: Option<u32> = None;
}

impl<'f, S: PushFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0> for PushExtensionsChain {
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
/// codec's body (docs/adr/0140): as [`PushExtensionsChain`] reads it, each entry read
/// by its form held in place.
#[allow(dead_code)]
struct PushExtensionsHeldChain;

impl ::sce_forge_runtime::codec::ChainEnds for PushExtensionsHeldChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = <PushExtensionsChain as ::sce_forge_runtime::codec::ChainEnds>::END;
    const DEPTH: Option<u32> = <PushExtensionsChain as ::sce_forge_runtime::codec::ChainEnds>::DEPTH;
}

impl<'f, S: PushFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0> for PushExtensionsHeldChain {
    type Kinds = ::sce_forge_runtime::codec::NoKinds;

    #[inline]
    fn read(_r: &mut SceReader<'f>, _a: &[u8; 0]) -> ExtEntryOwned<S> {
        ExtEntryOwned::<S>::read_inline(_r)
    }

    fn follows(_e: &ExtEntryOwned<S>) -> bool {
        <PushExtensionsChain as ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0>>::follows(_e)
    }
}

#[allow(dead_code)]
impl<S: PushStorage> PushIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: PushFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: PushFrom<'f> {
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
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: PushFrom<'f> {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
        let header = {
            let raw = cursor.take_array::<1>();
            raw[0]
        };
        WireexprOwned::<S>::read_into(cursor, &mut _out.keyexpr, (header >> 5) & 0x1, (header >> 6) & 0x1);
        if (header & 0x80u8) != 0 {
            cursor.hold_with(|cursor| _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                ::sce_forge_runtime::codec::read_chain_into::<PushExtensionsChain, _, 0>(cursor, _vec, [], &mut [])
            }));
        } else {
            _out.extensions = Default::default();
        }
        let _peek = cursor.peek_u8();
        // Dispatch on the tag field; each arm reads its body codec from the
        // reader where `_out.body` holds it, so no arm body is returned up
        // through the variant wrapper (docs/adr/0049). An arm is installed,
        // holding its body's default, only where `_out.body` holds another
        // arm: a destination that holds the arm already, as one a caller
        // reads frame after frame into does, is read into as it is, every
        // field of the body written by its read (docs/adr/0128). The default
        // arm (when declared) carries the runtime tag value so encode can
        // round-trip it back onto the wire.
        match _peek & 0x1F {
            1u8 => {
                if !matches!(_out.body, PushVariantIn::CodecZenohMsgPut(_)) {
                    _out.body = PushVariantIn::CodecZenohMsgPut(MsgPutOwned::<S>::default());
                }
                if let PushVariantIn::CodecZenohMsgPut(_b) = &mut _out.body {
                    MsgPutOwned::<S>::read_into(cursor, _b);
                }
            }
            2u8 => {
                if !matches!(_out.body, PushVariantIn::CodecZenohMsgDel(_)) {
                    _out.body = PushVariantIn::CodecZenohMsgDel(MsgDelOwned::<S>::default());
                }
                if let PushVariantIn::CodecZenohMsgDel(_b) = &mut _out.body {
                    MsgDelOwned::<S>::read_into(cursor, _b);
                }
            }
            other => {
                if let PushVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = PushUnknownTag(other);
                } else {
                    _out.body = PushVariantIn::Default {
                        tag: PushUnknownTag(other),
                        body: MsgPutOwned::<S>::default(),
                    };
                }
                if let PushVariantIn::Default { body: _b, .. } = &mut _out.body {
                    MsgPutOwned::<S>::read_into(cursor, _b);
                }
            }
        }
        _out.header = header;

    }

    /// [`Self::read_into`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_into_inline<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: PushFrom<'f> {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
        let header = {
            let raw = cursor.take_array::<1>();
            raw[0]
        };
        WireexprOwned::<S>::read_into_inline(cursor, &mut _out.keyexpr, (header >> 5) & 0x1, (header >> 6) & 0x1);
        if (header & 0x80u8) != 0 {
            cursor.hold_with(|cursor| _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                ::sce_forge_runtime::codec::read_chain_into::<PushExtensionsHeldChain, _, 0>(cursor, _vec, [], &mut [])
            }));
        } else {
            _out.extensions = Default::default();
        }
        let _peek = cursor.peek_u8();
        // Dispatch on the tag field; each arm reads its body codec from the
        // reader where `_out.body` holds it, so no arm body is returned up
        // through the variant wrapper (docs/adr/0049). An arm is installed,
        // holding its body's default, only where `_out.body` holds another
        // arm: a destination that holds the arm already, as one a caller
        // reads frame after frame into does, is read into as it is, every
        // field of the body written by its read (docs/adr/0128). The default
        // arm (when declared) carries the runtime tag value so encode can
        // round-trip it back onto the wire.
        match _peek & 0x1F {
            1u8 => {
                if !matches!(_out.body, PushVariantIn::CodecZenohMsgPut(_)) {
                    _out.body = PushVariantIn::CodecZenohMsgPut(MsgPutOwned::<S>::default());
                }
                if let PushVariantIn::CodecZenohMsgPut(_b) = &mut _out.body {
                    MsgPutOwned::<S>::read_into_inline(cursor, _b);
                }
            }
            2u8 => {
                if !matches!(_out.body, PushVariantIn::CodecZenohMsgDel(_)) {
                    _out.body = PushVariantIn::CodecZenohMsgDel(MsgDelOwned::<S>::default());
                }
                if let PushVariantIn::CodecZenohMsgDel(_b) = &mut _out.body {
                    MsgDelOwned::<S>::read_into_inline(cursor, _b);
                }
            }
            other => {
                if let PushVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = PushUnknownTag(other);
                } else {
                    _out.body = PushVariantIn::Default {
                        tag: PushUnknownTag(other),
                        body: MsgPutOwned::<S>::default(),
                    };
                }
                if let PushVariantIn::Default { body: _b, .. } = &mut _out.body {
                    MsgPutOwned::<S>::read_into_inline(cursor, _b);
                }
            }
        }
        _out.header = header;

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: PushFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read_into_inline`] of a value of its own: a list's entry, which the
    /// list then holds.
    #[inline(always)]
    pub fn read_inline<'f>(cursor: &mut SceReader<'f>) -> Self where S: PushFrom<'f> {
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
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: PushWrite {
        PushWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: PushWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `Push`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `Push` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum PushVariantForm<'s, A0: ?Sized, A1: ?Sized, D: ?Sized> {
    CodecZenohMsgPut(&'s A0),
    CodecZenohMsgDel(&'s A1),
    Default { tag: PushUnknownTag, body: &'s D },
}

impl<'s, A0: ?Sized, A1: ?Sized, D: ?Sized> PushVariantForm<'s, A0, A1, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohMsgPut(_) => 1,
            Self::CodecZenohMsgDel(_) => 2,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `Push` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`PushWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`PushSource`], by filling the
/// parts ([`PushParts::of`]).
#[doc(hidden)]
pub trait PushEnvelopeForm: ::sce_forge_runtime::__private::Form {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `keyexpr` field.
    fn keyexpr(&self) -> &impl super::wireexpr::WireexprForm;
    /// The `extensions` field.
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>>;
}

/// The forms of `Push` its printed body writes: their fields
/// ([`PushEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`PushSource`], by filling the
/// parts ([`PushParts::of`]).
#[doc(hidden)]
pub trait PushForm: PushEnvelopeForm {
    /// The arm of the variant this value holds.
    fn body(&self) -> PushVariantForm<'_, impl super::msg_put::MsgPutForm, impl super::msg_del::MsgDelForm, impl super::msg_put::MsgPutForm>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: PushEnvelopeForm + ?Sized> PushEnvelopeForm for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
    fn keyexpr(&self) -> &impl super::wireexpr::WireexprForm {
        (**self).keyexpr()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        (**self).extensions()
    }
}

impl<T: PushForm + ?Sized> PushForm for &T {
    fn body(&self) -> PushVariantForm<'_, impl super::msg_put::MsgPutForm, impl super::msg_del::MsgDelForm, impl super::msg_put::MsgPutForm> {
        (**self).body()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `Push` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`PushParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait PushEnvelopeSource {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `keyexpr` field.
    fn keyexpr(&self) -> super::wireexpr::WireexprParts<'_>;
    /// The `extensions` field.
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'_, super::ext_entry::ExtEntryParts<'_>>, { usize::MAX }, 1>>;
}

/// What a value of `Push` says: its presented fields ([`PushEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait PushSource: PushEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> PushPartsBody<'_>;
}

/// The arm of `Push`'s variant that [`PushParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum PushPartsBody<'a> {
    CodecZenohMsgPut(super::msg_put::MsgPutParts<'a>) = 0,
    CodecZenohMsgDel(super::msg_del::MsgDelParts<'a>) = 1,
    /// The tag the grammar could not name, and the body it holds.
    Default { tag: PushUnknownTag, body: super::msg_put::MsgPutParts<'a> } = 2,
}

/// A value of `Push` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct PushParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `keyexpr` field.
    pub keyexpr: super::wireexpr::WireexprParts<'a>,
    /// The `extensions` field.
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1>>,
    /// The arm of the variant this value holds.
    pub body: PushPartsBody<'a>,
}

/// The fields of [`PushParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct PushEnvelopeParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `keyexpr` field.
    pub keyexpr: super::wireexpr::WireexprParts<'a>,
    /// The `extensions` field.
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1>>,
}

impl<'a> ::sce_forge_runtime::__private::Form for PushParts<'a> {}

impl<'a> ::sce_forge_runtime::__private::Form for PushEnvelopeParts<'a> {}

impl<'a> PushEnvelopeForm for PushParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> &impl super::wireexpr::WireexprForm {
        &self.keyexpr
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
}

impl<'a> PushForm for PushParts<'a> {
    fn body(&self) -> PushVariantForm<'_, impl super::msg_put::MsgPutForm, impl super::msg_del::MsgDelForm, impl super::msg_put::MsgPutForm> {
        match &self.body {
            PushPartsBody::CodecZenohMsgPut(_b) => PushVariantForm::CodecZenohMsgPut(_b),
            PushPartsBody::CodecZenohMsgDel(_b) => PushVariantForm::CodecZenohMsgDel(_b),
            PushPartsBody::Default { tag, body } => PushVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        PushWire::write_printed(self, w)
    }
}

impl<'a> PushEnvelopeForm for PushEnvelopeParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> &impl super::wireexpr::WireexprForm {
        &self.keyexpr
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
}

#[allow(dead_code)]
impl<'a> PushParts<'a> {
    /// The parts of what `src` says, each accessor of [`PushSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: PushSource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            keyexpr: src.keyexpr(),
            extensions: src.extensions().into(),
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        PushWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl<'a> PushEnvelopeParts<'a> {
    /// The parts of what `src` says, each accessor of [`PushEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: PushEnvelopeSource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            keyexpr: src.keyexpr(),
            extensions: src.extensions().into(),
        }
    }
}

#[allow(dead_code)]
impl<'a> PushParts<'a> {
    /// The least value of `Push`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        header: 0,
        keyexpr: <super::wireexpr::WireexprParts<'a>>::VACANT,
        extensions: ::sce_forge_runtime::codec::Maybe::none(),
        body: PushPartsBody::CodecZenohMsgDel(<super::msg_del::MsgDelParts<'a>>::VACANT),
    };
}

impl<S: PushWrite> ::sce_forge_runtime::__private::Form for PushOwned<S> {}

impl<S: PushWrite> PushEnvelopeForm for PushOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> &impl super::wireexpr::WireexprForm {
        &self.keyexpr
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.list_iter())
    }
}

impl<S: PushWrite> PushForm for PushOwned<S> {
    fn body(&self) -> PushVariantForm<'_, impl super::msg_put::MsgPutForm, impl super::msg_del::MsgDelForm, impl super::msg_put::MsgPutForm> {
        match &self.body {
            PushOwnedVariant::CodecZenohMsgPut(_b) => PushVariantForm::CodecZenohMsgPut(_b),
            PushOwnedVariant::CodecZenohMsgDel(_b) => PushVariantForm::CodecZenohMsgDel(_b),
            PushOwnedVariant::Default { tag, body } => PushVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        PushWire::write_printed(self, w)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for PushView<'a> {}

impl<'a> PushEnvelopeForm for PushView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn keyexpr(&self) -> &impl super::wireexpr::WireexprForm {
        &self.keyexpr
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
}

impl<'a> PushForm for PushView<'a> {
    fn body(&self) -> PushVariantForm<'_, impl super::msg_put::MsgPutForm, impl super::msg_del::MsgDelForm, impl super::msg_put::MsgPutForm> {
        match &self.body {
            PushViewVariant::CodecZenohMsgPut(_b) => PushVariantForm::CodecZenohMsgPut(_b),
            PushViewVariant::CodecZenohMsgDel(_b) => PushVariantForm::CodecZenohMsgDel(_b),
            PushViewVariant::Default { tag, body } => PushVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        PushWire::write_printed(self, w)
    }
}

/// The codec `Push` itself: what writes a form of its value (its value,
/// its view or its parts, [`PushParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PushWire;

#[allow(dead_code)]
impl PushWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `Push::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: PushForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The tag of the arm `src` holds ([`PushVariantForm::tag`]).
    pub fn tag_of<S: PushForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: PushForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.keyexpr(), src.extensions(), w)?;
        match src.body() {
            PushVariantForm::CodecZenohMsgPut(_b) => super::msg_put::MsgPutForm::write_form(_b, w)?,
            PushVariantForm::CodecZenohMsgDel(_b) => super::msg_del::MsgDelForm::write_form(_b, w)?,
            PushVariantForm::Default { body: _b, .. } => super::msg_put::MsgPutForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The writes [`Self::write_printed`] makes before the body of the arm
    /// `src` holds, over the fields they read, each handed in as `src`
    /// returned it: one copy for the values whose fields have these types,
    /// whatever arm each holds (docs/adr/0126).
    #[inline(never)]
    fn write_envelope<K: SceSink>(_s_header: u8, _s_keyexpr: &impl super::wireexpr::WireexprForm, _s_extensions: Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>>, w: &mut K) -> Result<(), K::Error> {
        let _k_extensions: usize = _s_extensions.clone().map_or(0, |_l| _l.len());
        let _n_d_header_n_0: usize = usize::from(super::wireexpr::WireexprWire::input_n(_s_keyexpr));
        let _d_header_m: u8 = match super::wireexpr::WireexprForm::body(_s_keyexpr) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 };
        let _p_header_z_0: bool = _s_extensions.clone().is_some();
        let _v_header_n: u8 = _n_d_header_n_0 as u8;
        let _c_header: u8 = (((((_s_header & !0x20) | (_v_header_n << 5)) & !0x40) | (_d_header_m << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        w.write_u8(_c_header)?;
        super::wireexpr::WireexprForm::write_form(_s_keyexpr, w)?;
        if let Some(_v) = _s_extensions.clone() {
            for (_i, _e) in _v.enumerate() {
                super::ext_entry::ExtEntryForm::write_form_in(&_e, w, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions))?;
            }
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of<S: PushForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _n_d_header_n_0: usize = usize::from(super::wireexpr::WireexprWire::input_n(src.keyexpr()));
        let _d_header_m: u8 = match super::wireexpr::WireexprForm::body(src.keyexpr()) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 };
        let _p_header_z_0: bool = src.extensions().is_some();
        let _v_header_n: u8 = _n_d_header_n_0 as u8;
        let _c_header: u8 = (((((src.header() & !0x20) | (_v_header_n << 5)) & !0x40) | (_d_header_m << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        _n += super::wireexpr::WireexprWire::size_of(src.keyexpr());
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += match src.body() {
            PushVariantForm::CodecZenohMsgPut(_b) => super::msg_put::MsgPutWire::size_of(_b),
            PushVariantForm::CodecZenohMsgDel(_b) => super::msg_del::MsgDelWire::size_of(_b),
            PushVariantForm::Default { body: _b, .. } => super::msg_put::MsgPutWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `PushPartsBody::CodecZenohMsgPut`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_msg_put<K: SceSink>(src: &PushEnvelopeParts<'_>, body: &super::msg_put::MsgPutParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_msg_put(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_msg_put`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_msg_put<K: SceSink>(src: &PushEnvelopeParts<'_>, body: &super::msg_put::MsgPutParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.keyexpr(), src.extensions(), w)?;
        super::msg_put::MsgPutForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_msg_put`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_msg_put(src: &PushEnvelopeParts<'_>, body: &super::msg_put::MsgPutParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _n_d_header_n_0: usize = usize::from(super::wireexpr::WireexprWire::input_n(src.keyexpr()));
        let _d_header_m: u8 = match super::wireexpr::WireexprForm::body(src.keyexpr()) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 };
        let _p_header_z_0: bool = src.extensions().is_some();
        let _v_header_n: u8 = _n_d_header_n_0 as u8;
        let _c_header: u8 = (((((src.header() & !0x20) | (_v_header_n << 5)) & !0x40) | (_d_header_m << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        _n += super::wireexpr::WireexprWire::size_of(src.keyexpr());
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::msg_put::MsgPutWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `PushPartsBody::CodecZenohMsgDel`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_msg_del<K: SceSink>(src: &PushEnvelopeParts<'_>, body: &super::msg_del::MsgDelParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_msg_del(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_msg_del`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_msg_del<K: SceSink>(src: &PushEnvelopeParts<'_>, body: &super::msg_del::MsgDelParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.keyexpr(), src.extensions(), w)?;
        super::msg_del::MsgDelForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_msg_del`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_msg_del(src: &PushEnvelopeParts<'_>, body: &super::msg_del::MsgDelParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _n_d_header_n_0: usize = usize::from(super::wireexpr::WireexprWire::input_n(src.keyexpr()));
        let _d_header_m: u8 = match super::wireexpr::WireexprForm::body(src.keyexpr()) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 };
        let _p_header_z_0: bool = src.extensions().is_some();
        let _v_header_n: u8 = _n_d_header_n_0 as u8;
        let _c_header: u8 = (((((src.header() & !0x20) | (_v_header_n << 5)) & !0x40) | (_d_header_m << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        _n += super::wireexpr::WireexprWire::size_of(src.keyexpr());
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::msg_del::MsgDelWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the default arm, whose tag is `tag`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<K: SceSink>(src: &PushEnvelopeParts<'_>, tag: PushUnknownTag, body: &super::msg_put::MsgPutParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, tag, body, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<K: SceSink>(src: &PushEnvelopeParts<'_>, tag: PushUnknownTag, body: &super::msg_put::MsgPutParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = tag;
        Self::write_envelope(src.header(), src.keyexpr(), src.extensions(), w)?;
        super::msg_put::MsgPutForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_default(src: &PushEnvelopeParts<'_>, tag: PushUnknownTag, body: &super::msg_put::MsgPutParts<'_>) -> usize {
        let _ = tag;
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _n_d_header_n_0: usize = usize::from(super::wireexpr::WireexprWire::input_n(src.keyexpr()));
        let _d_header_m: u8 = match super::wireexpr::WireexprForm::body(src.keyexpr()) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 };
        let _p_header_z_0: bool = src.extensions().is_some();
        let _v_header_n: u8 = _n_d_header_n_0 as u8;
        let _c_header: u8 = (((((src.header() & !0x20) | (_v_header_n << 5)) & !0x40) | (_d_header_m << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        _n += super::wireexpr::WireexprWire::size_of(src.keyexpr());
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::msg_put::MsgPutWire::size_of(body);
        _n
    }
}

impl<S: PushForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for PushWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as PushForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl PushWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: PushForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: PushForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as PushForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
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
/// What a read of `PushView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait PushHook<'f>: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::wireexpr::WireexprHook<'f> + super::ext_entry::ExtEntryHook<'f> + super::msg_put::MsgPutHook<'f> + super::msg_del::MsgDelHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::wireexpr::WireexprHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::ext_entry::ExtEntryHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::msg_put::MsgPutHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::msg_del::MsgDelHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::ext_entry::ExtEntryHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::msg_put::MsgPutHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::msg_del::MsgDelHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::ext_entry::ExtEntryHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::msg_put::MsgPutHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::msg_del::MsgDelHook<'f>>::table_admission(self, entry, site) {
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
            || <Self as super::ext_entry::ExtEntryHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::msg_put::MsgPutHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::msg_del::MsgDelHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> PushHook<'f> for H where H: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::wireexpr::WireexprHook<'f> + super::ext_entry::ExtEntryHook<'f> + super::msg_put::MsgPutHook<'f> + super::msg_del::MsgDelHook<'f> {}

/// A `PushHook` as the hook the table of `PushView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct PushTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + PushHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for PushTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as PushHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as PushHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as PushHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as PushHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `Push` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct PushWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for PushWalk {
    type Entry<'b> = PushView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        PushView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: PushHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for PushWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        PushView::read_with(_r, _h)
    }
}

/// How the scan of a chain of `Push` in a body on the build's hot path reads
/// its entries: each by its form held in place, where the walk of its lists reads each
/// by its entry point (docs/adr/0140). No list names it as its type.
#[allow(dead_code)]
pub(super) struct PushHeldWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for PushHeldWalk {
    type Entry<'b> = PushView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        PushView::read_with_inline(_r, &mut ())
    }

    #[inline(always)]
    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {
        <PushWalk as ::sce_forge_runtime::codec::ListWalk<0>>::advance(_e, _s)
    }
}

impl<'f, H: PushHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for PushHeldWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        PushView::read_with_inline(_r, _h)
    }
}

/// The number each carrier of `Push` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for PushView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.header),
            _ => 0,
        }
    }
}
// `PushView` is what a decode of `Push` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `Push` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `Push::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum PushViewVariant<'a> {
    CodecZenohMsgPut(MsgPutView<'a>),
    CodecZenohMsgDel(MsgDelView<'a>),
    Default {
        tag: PushUnknownTag,
        body: MsgPutView<'a>,
    },
}

impl<'a> Default for PushViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohMsgPut(MsgPutView::default())
    }
}

/// The site the entries of the chain `extensions` are shown to a hook at
/// (docs/adr/0130), which a hook that tells its chains apart names rather
/// than spells (docs/adr/0199, D6).
pub const PUSH_EXTENSIONS_SITE: ::sce_forge_runtime::codec::ChainSite = ::sce_forge_runtime::codec::ChainSite { codec: "push", field: "extensions" };

/// The read of the body of an entry of the identity 0x42 the chain `extensions`
/// knows, by `codec_zenoh_timestamp_ext` (docs/adr/0199, D4).
fn read_push_extensions_body_0x42(reader: &mut ::sce_forge_runtime::codec::SceReader<'_>) {
    let _ = super::timestamp_ext::TimestampExtView::read(reader);
}

/// How `extensions` reads its entries: the walk of every list of `ExtEntryView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type PushExtensionsWalk = super::ext_entry::ExtEntryWalk;

/// What the chain `extensions` adds to the identities it knows (docs/adr/0199):
/// the value of its entries' carrier it reserves and the read of each body a
/// codec of its own reads, which its admission is ruled by.
const PUSH_EXTENSIONS_RULES: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x42, read: read_push_extensions_body_0x42 }]);

/// What the chain `extensions` admits of the entries it reads (docs/adr/0173):
/// the identities it knows, ascending, each with what a second entry of it does;
/// the bits of the entry's carrier an identity is; and the flag that marks an
/// entry mandatory. A participant's read judges each entry by it before its
/// hook is shown the entry.
static PUSH_EXTENSIONS_ADMIT: ::sce_forge_runtime::codec::ChainAdmit = ::sce_forge_runtime::codec::ChainAdmit::new(
    &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x33, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last), (0x47, ::sce_forge_runtime::codec::Repeat::Last)],
    ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
    ::sce_forge_runtime::codec::Span::range(4, 1),
).ruled(PUSH_EXTENSIONS_RULES);

/// How a view scans the chain `extensions` (docs/adr/0173): where it ends,
/// its depth and the bits of its entry's carrier that end it, as data the
/// runtime's one scan reads, handed beside the site its entries are shown to a
/// hook at.
static PUSH_EXTENSIONS_SCAN: ::sce_forge_runtime::codec::ChainScanTable<&'static ::sce_forge_runtime::codec::ChainAdmit> = ::sce_forge_runtime::codec::ChainScanTable::new(
    ::sce_forge_runtime::codec::ChainTable::new(
        ::sce_forge_runtime::codec::ChainEnd::Flag,
        None,
        ::sce_forge_runtime::codec::Span::range(7, 1),
        &[],
        0,
    ),
    0,
).admitting(&PUSH_EXTENSIONS_ADMIT);
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct PushView<'a> {
    pub header: u8,
    pub keyexpr: WireexprView<'a>,
    pub extensions: ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>,
    pub qos: ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>,
    pub ts_stack: ::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>,
    pub body: PushViewVariant<'a>,
}

impl<'a> Default for PushView<'a> {
    fn default() -> Self {
        Self {
            header: 0x1du8,
            keyexpr: Default::default(),
            extensions: Default::default(),
            qos: Default::default(),
            ts_stack: Default::default(),
            body: PushViewVariant::default(),
        }
    }
}
#[allow(dead_code)]
impl<'a> PushView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`PushIn::decode`], held as a view. On success the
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
    pub fn read_with<H: PushHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        let mut _out = Self::default();
        Self::read_into_with(cursor, &mut _out, _hook);
        _out
    }

    /// [`Self::read_with`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_with_inline<H: PushHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
        let header = {
            let raw = cursor.take_array::<1>();
            raw[0]
        };
        #[allow(clippy::needless_late_init)]
        let keyexpr: WireexprView<'a>;
        keyexpr = WireexprView::read_with_inline(cursor, (header >> 5) & 0x1, (header >> 6) & 0x1, _hook);
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        let mut _slots_extensions: [::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>; 2] = [::sce_forge_runtime::codec::Maybe::none(), ::sce_forge_runtime::codec::Maybe::none()];
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryHeldWalk, _, _, 0>(cursor, &PUSH_EXTENSIONS_SCAN, PUSH_EXTENSIONS_SITE, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, Some(&mut ::sce_forge_runtime::codec::KeepByIdentity::new(&PUSH_EXTENSIONS_ADMIT, 0, &[(0x21, 0), (0x47, 1)], &mut _slots_extensions)));
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
        let [_kept_qos, _kept_ts_stack] = _slots_extensions;
        let _peek = cursor.peek_u8();
        // Dispatch on the tag field; each arm reads its body's view as a value
        // from the reader and is made of it once, so no arm is installed
        // holding a default body before its body is read (docs/adr/0128). The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        let body = match _peek & 0x1F {
            1u8 => PushViewVariant::CodecZenohMsgPut(MsgPutView::read_with_inline(cursor, _hook)),
            2u8 => PushViewVariant::CodecZenohMsgDel(MsgDelView::read_with_inline(cursor, _hook)),
            other => PushViewVariant::Default {
                tag: PushUnknownTag(other),
                body: MsgPutView::read_with_inline(cursor, _hook),
            },
        };
        Self {
            header,
            keyexpr,
            extensions: extensions.into(),
            qos: _kept_qos,
            ts_stack: _kept_ts_stack,
            body,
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
    pub fn read_into_with<H: PushHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
        let header = {
            let raw = cursor.take_array::<1>();
            raw[0]
        };
        WireexprView::read_into_with(cursor, &mut _out.keyexpr, (header >> 5) & 0x1, (header >> 6) & 0x1, _hook);
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        let mut _slots_extensions: [::sce_forge_runtime::codec::Maybe<super::ext_entry::ExtEntryView<'a>>; 2] = [::sce_forge_runtime::codec::Maybe::none(), ::sce_forge_runtime::codec::Maybe::none()];
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryWalk, _, _, 0>(cursor, &PUSH_EXTENSIONS_SCAN, PUSH_EXTENSIONS_SITE, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, Some(&mut ::sce_forge_runtime::codec::KeepByIdentity::new(&PUSH_EXTENSIONS_ADMIT, 0, &[(0x21, 0), (0x47, 1)], &mut _slots_extensions)));
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
        let [_kept_qos, _kept_ts_stack] = _slots_extensions;
        let _peek = cursor.peek_u8();
        // Dispatch on the tag field; each arm reads its body's view where
        // `_out.body` holds it (docs/adr/0227), by one call: where it holds
        // another arm, the arm is first made holding its body's default, as
        // the eager form installs it, so the body is read in place by its read
        // into place alone and no value read of it is reached from here
        // (docs/adr/0227, amendment of 2026-12-13). A destination read into
        // frame after frame holds the arm already and is read as it is. The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        match _peek & 0x1F {
            1u8 => {
                if !matches!(_out.body, PushViewVariant::CodecZenohMsgPut(_)) {
                    _out.body = PushViewVariant::CodecZenohMsgPut(MsgPutView::default());
                }
                if let PushViewVariant::CodecZenohMsgPut(_b) = &mut _out.body {
                    MsgPutView::read_into_with(cursor, _b, _hook);
                }
            }
            2u8 => {
                if !matches!(_out.body, PushViewVariant::CodecZenohMsgDel(_)) {
                    _out.body = PushViewVariant::CodecZenohMsgDel(MsgDelView::default());
                }
                if let PushViewVariant::CodecZenohMsgDel(_b) = &mut _out.body {
                    MsgDelView::read_into_with(cursor, _b, _hook);
                }
            }
            other => {
                if let PushViewVariant::Default { tag: _t, .. } = &mut _out.body {
                    *_t = PushUnknownTag(other);
                } else {
                    _out.body = PushViewVariant::Default {
                        tag: PushUnknownTag(other),
                        body: MsgPutView::default(),
                    };
                }
                if let PushViewVariant::Default { body: _b, .. } = &mut _out.body {
                    MsgPutView::read_into_with(cursor, _b, _hook);
                }
            }
        }
        _out.header = header;
        _out.extensions = extensions.into();
        _out.qos = _kept_qos;
        _out.ts_stack = _kept_ts_stack;

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: PushHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`PushIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut PushIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: PushLentStorage {
        _out.header = self.header;
        self.keyexpr.into_builder(&mut _out.keyexpr)?;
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
        match &self.body {
            PushViewVariant::CodecZenohMsgPut(_b) => {
                _out.body = PushVariantIn::CodecZenohMsgPut(Default::default());
                if let PushVariantIn::CodecZenohMsgPut(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            PushViewVariant::CodecZenohMsgDel(_b) => {
                _out.body = PushVariantIn::CodecZenohMsgDel(Default::default());
                if let PushVariantIn::CodecZenohMsgDel(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            PushViewVariant::Default { tag, body } => {
                _out.body = PushVariantIn::Default {
                    tag: *tag,
                    body: Default::default(),
                };
                if let PushVariantIn::Default { body: _o, .. } = &mut _out.body {
                    body.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`PushIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        PushWire::encode_form(self, w)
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

    pub fn n(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn m(&self) -> bool {
        (self.header & 0x40) != 0
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

// ── Owned projection (storage-parameterised native form) ─────────────
// `Push<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `PushOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `PushOwned<Heap>` holds growable
// containers with the declared capacities advisory, `PushOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `PushOwned` alone is the build's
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
// `let v: PushOwned = PushOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> PushVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: PushLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: PushFrom<'a>>(self) -> Result<PushOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohMsgPut(_b) => PushOwnedVariant::CodecZenohMsgPut(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohMsgDel(_b) => PushOwnedVariant::CodecZenohMsgDel(_b.try_into_owned_in::<S>()?),
            Self::Default { tag, body } => PushOwnedVariant::Default { tag, body: body.try_into_owned_in::<S>()? },
        })
    }
}

#[allow(dead_code)]
impl<S: PushStorage> PushOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn try_as_borrowed(&self) -> Result<PushVariantIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut PushVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        match self {
            PushOwnedVariant::CodecZenohMsgPut(_b) => {
                *_out = PushVariantIn::CodecZenohMsgPut(Default::default());
                if let PushVariantIn::CodecZenohMsgPut(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            PushOwnedVariant::CodecZenohMsgDel(_b) => {
                *_out = PushVariantIn::CodecZenohMsgDel(Default::default());
                if let PushVariantIn::CodecZenohMsgDel(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            PushOwnedVariant::Default { tag, body } => {
                *_out = PushVariantIn::Default { tag: *tag, body: Default::default() };
                if let PushVariantIn::Default { body: _o, .. } = _out {
                    body.try_as_borrowed_into(_o)?;
                }
            }
        }
        Ok(())
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `Push<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> PushIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: PushLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`PushOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: PushFrom<'a>>(self) -> Result<PushOwned<S>, CodecError> {
        Ok(PushOwned {
            header: self.header,
            keyexpr: self.keyexpr.try_into_owned_in::<S>()?,
            extensions: ::sce_forge_runtime::codec::try_collect_optional(self.extensions, |_e| _e.try_into_owned_in::<S>())?,
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: PushStorage> PushOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<PushIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut PushIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        _out.header = self.header;
        self.keyexpr.as_borrowed_into(&mut _out.keyexpr);
        match self.extensions.as_option() {
            Some(_l) => _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_d| ::sce_forge_runtime::codec::try_project_bounded_into(_d, _l.inner(), |_e| Ok(_e.as_borrowed())))?,
            None => _out.extensions = Default::default(),
        }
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
    pub fn transcode_in<D: for<'x> PushFrom<'x>>(&self) -> Result<PushOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `Push` asks of a storage profile
/// beside PushStorage: that it is an origin profile, and
/// that each byte string and text of `Push` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait PushOrigin: PushStorage + ::sce_forge_runtime::codec::OriginStorage + super::wireexpr::WireexprOrigin + super::ext_entry::ExtEntryOrigin + super::msg_put::MsgPutOrigin + super::msg_del::MsgDelOrigin {}

impl<S: PushStorage + ::sce_forge_runtime::codec::OriginStorage + super::wireexpr::WireexprOrigin + super::ext_entry::ExtEntryOrigin + super::msg_put::MsgPutOrigin + super::msg_del::MsgDelOrigin> PushOrigin for S {}

#[allow(dead_code)]
impl<'a, D> PushVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: PushLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: PushOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<PushOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohMsgPut(_b) => PushOwnedVariant::CodecZenohMsgPut(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohMsgDel(_b) => PushOwnedVariant::CodecZenohMsgDel(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default { tag, body } => PushOwnedVariant::Default { tag, body: body.try_into_owned_in_origin::<S>(origin)? },
        })
    }
}

#[allow(dead_code)]
impl<'a, D> PushIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: PushLentStorage {
    /// Project this borrowed view into an owned [`PushOwned`]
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
    pub fn try_into_owned_in_origin<S: PushOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<PushOwned<S>, CodecError> {
        Ok(PushOwned {
            header: self.header,
            keyexpr: self.keyexpr.try_into_owned_in_origin::<S>(origin)?,
            extensions: ::sce_forge_runtime::codec::try_collect_optional(self.extensions, |_e| _e.try_into_owned_in_origin::<S>(origin))?,
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}