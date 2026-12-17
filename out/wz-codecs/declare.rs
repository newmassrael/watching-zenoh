// SCE-MAP: declare:50 :: _forge_body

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
use super::decl_final::DeclFinalView;
use super::decl_kexpr::DeclKexprView;
use super::undecl_kexpr::UndeclKexprView;
use super::decl_subscriber::DeclSubscriberView;
use super::decl_queryable::DeclQueryableView;
use super::decl_token::DeclTokenView;
use super::undecl_subscriber::UndeclSubscriberView;
use super::undecl_queryable::UndeclQueryableView;
use super::undecl_token::UndeclTokenView;

/// A tag `Declare` names no arm for, which its default arm holds: a
/// value inside the 5 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct DeclareUnknownTag(u8);

#[allow(dead_code)]
impl DeclareUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits or
    /// is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            0..=7 | 26 => None,
            _ if tag > 31 => None,
            _ => Some(Self(tag)),
        }
    }

    /// The tag.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl ::sce_forge_runtime::codec::UnknownTag for DeclareUnknownTag {
    const SPACE: ::sce_forge_runtime::codec::TagSpace =
        ::sce_forge_runtime::codec::TagSpace::new(31, &[(0, 7), (26, 26)]);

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
use super::ext_entry::ExtEntryOwned;
use super::decl_final::DeclFinalOwned;
use super::decl_kexpr::DeclKexprOwned;
use super::undecl_kexpr::UndeclKexprOwned;
use super::decl_subscriber::DeclSubscriberOwned;
use super::decl_queryable::DeclQueryableOwned;
use super::decl_token::DeclTokenOwned;
use super::undecl_subscriber::UndeclSubscriberOwned;
use super::undecl_queryable::UndeclQueryableOwned;
use super::undecl_token::UndeclTokenOwned;
/// The field `extensions` of `Declare`, which a storage profile
/// answers for by this type.
#[allow(dead_code)]
pub struct DeclareExtensionsField;

// `Inline` does not answer for `extensions`: the protocol states no bound of
// it, so it is held only by a profile whose container grows, or by a deployment
// that gives it a capacity (docs/adr/0077 §7).

/// What `DeclareIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait DeclareStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<DeclareExtensionsField> + super::ext_entry::ExtEntryStorage + super::decl_final::DeclFinalStorage + super::decl_kexpr::DeclKexprStorage + super::undecl_kexpr::UndeclKexprStorage + super::decl_subscriber::DeclSubscriberStorage + super::decl_queryable::DeclQueryableStorage + super::decl_token::DeclTokenStorage + super::undecl_subscriber::UndeclSubscriberStorage + super::undecl_queryable::UndeclQueryableStorage + super::undecl_token::UndeclTokenStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<DeclareExtensionsField> + super::ext_entry::ExtEntryStorage + super::decl_final::DeclFinalStorage + super::decl_kexpr::DeclKexprStorage + super::undecl_kexpr::UndeclKexprStorage + super::decl_subscriber::DeclSubscriberStorage + super::decl_queryable::DeclQueryableStorage + super::decl_token::DeclTokenStorage + super::undecl_subscriber::UndeclSubscriberStorage + super::undecl_queryable::UndeclQueryableStorage + super::undecl_token::UndeclTokenStorage> DeclareStorage for S {}

/// What `DeclareIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `Declare` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait DeclareLentStorage: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<DeclareExtensionsField> + super::ext_entry::ExtEntryLentStorage + super::decl_final::DeclFinalLentStorage + super::decl_kexpr::DeclKexprLentStorage + super::undecl_kexpr::UndeclKexprLentStorage + super::decl_subscriber::DeclSubscriberLentStorage + super::decl_queryable::DeclQueryableLentStorage + super::decl_token::DeclTokenLentStorage + super::undecl_subscriber::UndeclSubscriberLentStorage + super::undecl_queryable::UndeclQueryableLentStorage + super::undecl_token::UndeclTokenLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + ::sce_forge_runtime::codec::HoldsList<DeclareExtensionsField> + super::ext_entry::ExtEntryLentStorage + super::decl_final::DeclFinalLentStorage + super::decl_kexpr::DeclKexprLentStorage + super::undecl_kexpr::UndeclKexprLentStorage + super::decl_subscriber::DeclSubscriberLentStorage + super::decl_queryable::DeclQueryableLentStorage + super::decl_token::DeclTokenLentStorage + super::undecl_subscriber::UndeclSubscriberLentStorage + super::undecl_queryable::UndeclQueryableLentStorage + super::undecl_token::UndeclTokenLentStorage> DeclareLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside DeclareStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (DeclareStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait DeclareFrom<'f>: DeclareStorage + super::ext_entry::ExtEntryFrom<'f> + super::decl_final::DeclFinalFrom<'f> + super::decl_kexpr::DeclKexprFrom<'f> + super::undecl_kexpr::UndeclKexprFrom<'f> + super::decl_subscriber::DeclSubscriberFrom<'f> + super::decl_queryable::DeclQueryableFrom<'f> + super::decl_token::DeclTokenFrom<'f> + super::undecl_subscriber::UndeclSubscriberFrom<'f> + super::undecl_queryable::UndeclQueryableFrom<'f> + super::undecl_token::UndeclTokenFrom<'f> {
    /// Read a `DeclareIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> DeclareIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut DeclareIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: DeclareStorage + super::ext_entry::ExtEntryFrom<'f> + super::decl_final::DeclFinalFrom<'f> + super::decl_kexpr::DeclKexprFrom<'f> + super::undecl_kexpr::UndeclKexprFrom<'f> + super::decl_subscriber::DeclSubscriberFrom<'f> + super::decl_queryable::DeclQueryableFrom<'f> + super::decl_token::DeclTokenFrom<'f> + super::undecl_subscriber::UndeclSubscriberFrom<'f> + super::undecl_queryable::UndeclQueryableFrom<'f> + super::undecl_token::UndeclTokenFrom<'f>> DeclareFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> DeclareIn<S> {
        DeclareIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut DeclareIn<S>) {
        DeclareIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `DeclareIn`, or of a codec it holds, asks of a
/// storage profile beside DeclareStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait DeclareStated: DeclareStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<DeclareExtensionsField> + super::ext_entry::ExtEntryStated + super::decl_final::DeclFinalStated + super::decl_kexpr::DeclKexprStated + super::undecl_kexpr::UndeclKexprStated + super::decl_subscriber::DeclSubscriberStated + super::decl_queryable::DeclQueryableStated + super::decl_token::DeclTokenStated + super::undecl_subscriber::UndeclSubscriberStated + super::undecl_queryable::UndeclQueryableStated + super::undecl_token::UndeclTokenStated {}

impl<S: DeclareStorage + ::sce_forge_runtime::table::StatedProfile + ::sce_forge_runtime::table::StatesList<DeclareExtensionsField> + super::ext_entry::ExtEntryStated + super::decl_final::DeclFinalStated + super::decl_kexpr::DeclKexprStated + super::undecl_kexpr::UndeclKexprStated + super::decl_subscriber::DeclSubscriberStated + super::decl_queryable::DeclQueryableStated + super::decl_token::DeclTokenStated + super::undecl_subscriber::UndeclSubscriberStated + super::undecl_queryable::UndeclQueryableStated + super::undecl_token::UndeclTokenStated> DeclareStated for S {}

/// What an encode of `DeclareIn` asks of a storage profile beside
/// DeclareStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (DeclareStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait DeclareWrite: DeclareStorage + super::ext_entry::ExtEntryWrite + super::decl_final::DeclFinalWrite + super::decl_kexpr::DeclKexprWrite + super::undecl_kexpr::UndeclKexprWrite + super::decl_subscriber::DeclSubscriberWrite + super::decl_queryable::DeclQueryableWrite + super::decl_token::DeclTokenWrite + super::undecl_subscriber::UndeclSubscriberWrite + super::undecl_queryable::UndeclQueryableWrite + super::undecl_token::UndeclTokenWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &DeclareIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: DeclareStorage + super::ext_entry::ExtEntryWrite + super::decl_final::DeclFinalWrite + super::decl_kexpr::DeclKexprWrite + super::undecl_kexpr::UndeclKexprWrite + super::decl_subscriber::DeclSubscriberWrite + super::decl_queryable::DeclQueryableWrite + super::decl_token::DeclTokenWrite + super::undecl_subscriber::UndeclSubscriberWrite + super::undecl_queryable::UndeclQueryableWrite + super::undecl_token::UndeclTokenWrite> DeclareWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &DeclareIn<S>, w: &mut K) -> Result<(), K::Error> {
        DeclareWire::write_printed(value, w)
    }
}
// `DeclareIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `Declare<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `DeclareOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct DeclareIn<S: DeclareStorage> {
    pub header: u8,
    pub interest_id: ::sce_forge_runtime::codec::Maybe<u64>,
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<<S as ::sce_forge_runtime::codec::HoldsList<DeclareExtensionsField>>::List<ExtEntryOwned<S>>, { usize::MAX }, 1>>,
    pub body: DeclareVariantIn<S>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `DeclareIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type DeclareOwned<S> = DeclareIn<S>;

impl<S: DeclareStorage> Default for DeclareIn<S> {
    fn default() -> Self {
        Self {
            header: 0x1eu8,
            interest_id: Default::default(),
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
pub enum DeclareVariantIn<S: DeclareStorage> {
    CodecZenohDeclKexpr(DeclKexprOwned<S>),
    CodecZenohUndeclKexpr(UndeclKexprOwned<S>),
    CodecZenohDeclSubscriber(DeclSubscriberOwned<S>),
    CodecZenohUndeclSubscriber(UndeclSubscriberOwned<S>),
    CodecZenohDeclQueryable(DeclQueryableOwned<S>),
    CodecZenohUndeclQueryable(UndeclQueryableOwned<S>),
    CodecZenohDeclToken(DeclTokenOwned<S>),
    CodecZenohUndeclToken(UndeclTokenOwned<S>),
    CodecZenohDeclFinal(DeclFinalOwned<S>),
    Default {
        tag: DeclareUnknownTag,
        body: DeclFinalOwned<S>,
    },
}


#[allow(dead_code)]
pub type DeclareOwnedVariant<S> = DeclareVariantIn<S>;

impl<S: DeclareStorage> Default for DeclareVariantIn<S> {
    fn default() -> Self {
        // RFC variant-default-uniformity: pick the declared default
        // arm (`<sce:arm default="true"/>`) so a freshly-constructed
        // envelope round-trips byte-exactly through `encode() ->
        // decode()` — pairs with the inner codec's `<sce:flag value=>`
        // -baked `Default::default()` to close the dispatch loop.
        Self::CodecZenohDeclFinal(DeclFinalOwned::<S>::default())
    }
}

// `Declare` is not a table of its value's layout (docs/adr/0180, D1):
// its variant's tag is a byte its arm's body reads again, which no table states, so every build reads and writes it by its printed body.

// `Declare` by the size model (docs/adr/0203): printed: no table states it, since its variant's tag is a byte its arm's body reads again, which no table states.

/// How the chain `extensions` is read (docs/adr/0136): where it ends, and
/// how each entry is read, what it carries to the next and the kinds the
/// gates ask of it, each a part of this type, so the runtime's read of the
/// chain calls each by name.
#[allow(dead_code)]
pub struct DeclareExtensionsChain;

impl ::sce_forge_runtime::codec::ChainEnds for DeclareExtensionsChain {
    const END: ::sce_forge_runtime::codec::ChainEnd = ::sce_forge_runtime::codec::ChainEnd::Flag;
    const DEPTH: Option<u32> = None;
}

impl<'f, S: DeclareFrom<'f>> ::sce_forge_runtime::codec::ChainRule<'f, ExtEntryOwned<S>, 0> for DeclareExtensionsChain {
    type Kinds = ::sce_forge_runtime::codec::NoKinds;

    #[inline]
    fn read(_r: &mut SceReader<'f>, _a: &[u8; 0]) -> ExtEntryOwned<S> {
        ExtEntryOwned::<S>::read(_r)
    }

    fn follows(_e: &ExtEntryOwned<S>) -> bool {
        _e.z()
    }
}

#[allow(dead_code)]
impl<S: DeclareStorage> DeclareIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: DeclareFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: DeclareFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: DeclareFrom<'f> {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
        let header = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let interest_id = if (header & 0x20u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u64(cursor);
            Some(_v)
        } else {
            None
        };
        if (header & 0x80u8) != 0 {
            cursor.hold_with(|cursor| _out.extensions.get_or_insert_with(::sce_forge_runtime::codec::Unfilled::unfilled).refill(|_vec| {
                ::sce_forge_runtime::codec::read_chain_into::<DeclareExtensionsChain, _, 0>(cursor, _vec, [], &mut [])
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
            0u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohDeclKexpr(_)) {
                    _out.body = DeclareVariantIn::CodecZenohDeclKexpr(DeclKexprOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohDeclKexpr(_b) = &mut _out.body {
                    DeclKexprOwned::<S>::read_into(cursor, _b);
                }
            }
            1u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohUndeclKexpr(_)) {
                    _out.body = DeclareVariantIn::CodecZenohUndeclKexpr(UndeclKexprOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohUndeclKexpr(_b) = &mut _out.body {
                    UndeclKexprOwned::<S>::read_into(cursor, _b);
                }
            }
            2u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohDeclSubscriber(_)) {
                    _out.body = DeclareVariantIn::CodecZenohDeclSubscriber(DeclSubscriberOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohDeclSubscriber(_b) = &mut _out.body {
                    DeclSubscriberOwned::<S>::read_into(cursor, _b);
                }
            }
            3u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohUndeclSubscriber(_)) {
                    _out.body = DeclareVariantIn::CodecZenohUndeclSubscriber(UndeclSubscriberOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohUndeclSubscriber(_b) = &mut _out.body {
                    UndeclSubscriberOwned::<S>::read_into(cursor, _b);
                }
            }
            4u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohDeclQueryable(_)) {
                    _out.body = DeclareVariantIn::CodecZenohDeclQueryable(DeclQueryableOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohDeclQueryable(_b) = &mut _out.body {
                    DeclQueryableOwned::<S>::read_into(cursor, _b);
                }
            }
            5u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohUndeclQueryable(_)) {
                    _out.body = DeclareVariantIn::CodecZenohUndeclQueryable(UndeclQueryableOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohUndeclQueryable(_b) = &mut _out.body {
                    UndeclQueryableOwned::<S>::read_into(cursor, _b);
                }
            }
            6u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohDeclToken(_)) {
                    _out.body = DeclareVariantIn::CodecZenohDeclToken(DeclTokenOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohDeclToken(_b) = &mut _out.body {
                    DeclTokenOwned::<S>::read_into(cursor, _b);
                }
            }
            7u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohUndeclToken(_)) {
                    _out.body = DeclareVariantIn::CodecZenohUndeclToken(UndeclTokenOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohUndeclToken(_b) = &mut _out.body {
                    UndeclTokenOwned::<S>::read_into(cursor, _b);
                }
            }
            26u8 => {
                if !matches!(_out.body, DeclareVariantIn::CodecZenohDeclFinal(_)) {
                    _out.body = DeclareVariantIn::CodecZenohDeclFinal(DeclFinalOwned::<S>::default());
                }
                if let DeclareVariantIn::CodecZenohDeclFinal(_b) = &mut _out.body {
                    DeclFinalOwned::<S>::read_into(cursor, _b);
                }
            }
            other => {
                if let DeclareVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = DeclareUnknownTag(other);
                } else {
                    _out.body = DeclareVariantIn::Default {
                        tag: DeclareUnknownTag(other),
                        body: DeclFinalOwned::<S>::default(),
                    };
                }
                if let DeclareVariantIn::Default { body: _b, .. } = &mut _out.body {
                    DeclFinalOwned::<S>::read_into(cursor, _b);
                }
            }
        }
        _out.header = header;
        _out.interest_id = interest_id.into();

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: DeclareFrom<'f> {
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

    pub fn i(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn set_i(&mut self, v: bool) {
        if v {
            self.header |= 0x20;
        } else {
            self.header &= !0x20;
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
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: DeclareWrite {
        DeclareWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: DeclareWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `Declare`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `Declare` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum DeclareVariantForm<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, A8: ?Sized, D: ?Sized> {
    CodecZenohDeclKexpr(&'s A0),
    CodecZenohUndeclKexpr(&'s A1),
    CodecZenohDeclSubscriber(&'s A2),
    CodecZenohUndeclSubscriber(&'s A3),
    CodecZenohDeclQueryable(&'s A4),
    CodecZenohUndeclQueryable(&'s A5),
    CodecZenohDeclToken(&'s A6),
    CodecZenohUndeclToken(&'s A7),
    CodecZenohDeclFinal(&'s A8),
    Default { tag: DeclareUnknownTag, body: &'s D },
}

impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, A8: ?Sized, D: ?Sized> DeclareVariantForm<'s, A0, A1, A2, A3, A4, A5, A6, A7, A8, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohDeclKexpr(_) => 0,
            Self::CodecZenohUndeclKexpr(_) => 1,
            Self::CodecZenohDeclSubscriber(_) => 2,
            Self::CodecZenohUndeclSubscriber(_) => 3,
            Self::CodecZenohDeclQueryable(_) => 4,
            Self::CodecZenohUndeclQueryable(_) => 5,
            Self::CodecZenohDeclToken(_) => 6,
            Self::CodecZenohUndeclToken(_) => 7,
            Self::CodecZenohDeclFinal(_) => 26,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `Declare` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`DeclareWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`DeclareSource`], by filling the
/// parts ([`DeclareParts::of`]).
#[doc(hidden)]
pub trait DeclareEnvelopeForm: ::sce_forge_runtime::__private::Form {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `interest_id` field.
    fn interest_id(&self) -> Option<u64>;
    /// The `extensions` field.
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>>;
}

/// The forms of `Declare` its printed body writes: their fields
/// ([`DeclareEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`DeclareSource`], by filling the
/// parts ([`DeclareParts::of`]).
#[doc(hidden)]
pub trait DeclareForm: DeclareEnvelopeForm {
    /// The arm of the variant this value holds.
    fn body(&self) -> DeclareVariantForm<'_, impl super::decl_kexpr::DeclKexprForm, impl super::undecl_kexpr::UndeclKexprForm, impl super::decl_subscriber::DeclSubscriberForm, impl super::undecl_subscriber::UndeclSubscriberForm, impl super::decl_queryable::DeclQueryableForm, impl super::undecl_queryable::UndeclQueryableForm, impl super::decl_token::DeclTokenForm, impl super::undecl_token::UndeclTokenForm, impl super::decl_final::DeclFinalForm, impl super::decl_final::DeclFinalForm>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: DeclareEnvelopeForm + ?Sized> DeclareEnvelopeForm for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
    fn interest_id(&self) -> Option<u64> {
        (**self).interest_id()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        (**self).extensions()
    }
}

impl<T: DeclareForm + ?Sized> DeclareForm for &T {
    fn body(&self) -> DeclareVariantForm<'_, impl super::decl_kexpr::DeclKexprForm, impl super::undecl_kexpr::UndeclKexprForm, impl super::decl_subscriber::DeclSubscriberForm, impl super::undecl_subscriber::UndeclSubscriberForm, impl super::decl_queryable::DeclQueryableForm, impl super::undecl_queryable::UndeclQueryableForm, impl super::decl_token::DeclTokenForm, impl super::undecl_token::UndeclTokenForm, impl super::decl_final::DeclFinalForm, impl super::decl_final::DeclFinalForm> {
        (**self).body()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `Declare` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`DeclareParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait DeclareEnvelopeSource {
    /// The `header` field.
    fn header(&self) -> u8;
    /// The `interest_id` field.
    fn interest_id(&self) -> Option<u64>;
    /// The `extensions` field.
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'_, super::ext_entry::ExtEntryParts<'_>>, { usize::MAX }, 1>>;
}

/// What a value of `Declare` says: its presented fields ([`DeclareEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait DeclareSource: DeclareEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> DeclarePartsBody<'_>;
}

/// The arm of `Declare`'s variant that [`DeclareParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum DeclarePartsBody<'a> {
    CodecZenohDeclKexpr(super::decl_kexpr::DeclKexprParts<'a>) = 0,
    CodecZenohUndeclKexpr(super::undecl_kexpr::UndeclKexprParts<'a>) = 1,
    CodecZenohDeclSubscriber(super::decl_subscriber::DeclSubscriberParts<'a>) = 2,
    CodecZenohUndeclSubscriber(super::undecl_subscriber::UndeclSubscriberParts<'a>) = 3,
    CodecZenohDeclQueryable(super::decl_queryable::DeclQueryableParts<'a>) = 4,
    CodecZenohUndeclQueryable(super::undecl_queryable::UndeclQueryableParts<'a>) = 5,
    CodecZenohDeclToken(super::decl_token::DeclTokenParts<'a>) = 6,
    CodecZenohUndeclToken(super::undecl_token::UndeclTokenParts<'a>) = 7,
    CodecZenohDeclFinal(super::decl_final::DeclFinalParts<'a>) = 8,
    /// The tag the grammar could not name, and the body it holds.
    Default { tag: DeclareUnknownTag, body: super::decl_final::DeclFinalParts<'a> } = 9,
}

/// A value of `Declare` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct DeclareParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `interest_id` field.
    pub interest_id: ::sce_forge_runtime::codec::Maybe<u64>,
    /// The `extensions` field.
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1>>,
    /// The arm of the variant this value holds.
    pub body: DeclarePartsBody<'a>,
}

/// The fields of [`DeclareParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct DeclareEnvelopeParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The `interest_id` field.
    pub interest_id: ::sce_forge_runtime::codec::Maybe<u64>,
    /// The `extensions` field.
    pub extensions: ::sce_forge_runtime::codec::Maybe<::sce_forge_runtime::codec::Bounded<::sce_forge_runtime::codec::FrameSlice<'a, super::ext_entry::ExtEntryParts<'a>>, { usize::MAX }, 1>>,
}

impl<'a> ::sce_forge_runtime::__private::Form for DeclareParts<'a> {}

impl<'a> ::sce_forge_runtime::__private::Form for DeclareEnvelopeParts<'a> {}

impl<'a> DeclareEnvelopeForm for DeclareParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn interest_id(&self) -> Option<u64> {
        self.interest_id.as_option().copied()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
}

impl<'a> DeclareForm for DeclareParts<'a> {
    fn body(&self) -> DeclareVariantForm<'_, impl super::decl_kexpr::DeclKexprForm, impl super::undecl_kexpr::UndeclKexprForm, impl super::decl_subscriber::DeclSubscriberForm, impl super::undecl_subscriber::UndeclSubscriberForm, impl super::decl_queryable::DeclQueryableForm, impl super::undecl_queryable::UndeclQueryableForm, impl super::decl_token::DeclTokenForm, impl super::undecl_token::UndeclTokenForm, impl super::decl_final::DeclFinalForm, impl super::decl_final::DeclFinalForm> {
        match &self.body {
            DeclarePartsBody::CodecZenohDeclKexpr(_b) => DeclareVariantForm::CodecZenohDeclKexpr(_b),
            DeclarePartsBody::CodecZenohUndeclKexpr(_b) => DeclareVariantForm::CodecZenohUndeclKexpr(_b),
            DeclarePartsBody::CodecZenohDeclSubscriber(_b) => DeclareVariantForm::CodecZenohDeclSubscriber(_b),
            DeclarePartsBody::CodecZenohUndeclSubscriber(_b) => DeclareVariantForm::CodecZenohUndeclSubscriber(_b),
            DeclarePartsBody::CodecZenohDeclQueryable(_b) => DeclareVariantForm::CodecZenohDeclQueryable(_b),
            DeclarePartsBody::CodecZenohUndeclQueryable(_b) => DeclareVariantForm::CodecZenohUndeclQueryable(_b),
            DeclarePartsBody::CodecZenohDeclToken(_b) => DeclareVariantForm::CodecZenohDeclToken(_b),
            DeclarePartsBody::CodecZenohUndeclToken(_b) => DeclareVariantForm::CodecZenohUndeclToken(_b),
            DeclarePartsBody::CodecZenohDeclFinal(_b) => DeclareVariantForm::CodecZenohDeclFinal(_b),
            DeclarePartsBody::Default { tag, body } => DeclareVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        DeclareWire::write_printed(self, w)
    }
}

impl<'a> DeclareEnvelopeForm for DeclareEnvelopeParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn interest_id(&self) -> Option<u64> {
        self.interest_id.as_option().copied()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
}

#[allow(dead_code)]
impl<'a> DeclareParts<'a> {
    /// The parts of what `src` says, each accessor of [`DeclareSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: DeclareSource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            interest_id: src.interest_id().into(),
            extensions: src.extensions().into(),
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        DeclareWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl<'a> DeclareEnvelopeParts<'a> {
    /// The parts of what `src` says, each accessor of [`DeclareEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: DeclareEnvelopeSource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            interest_id: src.interest_id().into(),
            extensions: src.extensions().into(),
        }
    }
}

#[allow(dead_code)]
impl<'a> DeclareParts<'a> {
    /// The least value of `Declare`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        header: 0,
        interest_id: ::sce_forge_runtime::codec::Maybe::none(),
        extensions: ::sce_forge_runtime::codec::Maybe::none(),
        body: DeclarePartsBody::CodecZenohDeclFinal(<super::decl_final::DeclFinalParts<'a>>::VACANT),
    };
}

impl<S: DeclareWrite> ::sce_forge_runtime::__private::Form for DeclareOwned<S> {}

impl<S: DeclareWrite> DeclareEnvelopeForm for DeclareOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
    fn interest_id(&self) -> Option<u64> {
        self.interest_id.as_option().copied()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.list_iter())
    }
}

impl<S: DeclareWrite> DeclareForm for DeclareOwned<S> {
    fn body(&self) -> DeclareVariantForm<'_, impl super::decl_kexpr::DeclKexprForm, impl super::undecl_kexpr::UndeclKexprForm, impl super::decl_subscriber::DeclSubscriberForm, impl super::undecl_subscriber::UndeclSubscriberForm, impl super::decl_queryable::DeclQueryableForm, impl super::undecl_queryable::UndeclQueryableForm, impl super::decl_token::DeclTokenForm, impl super::undecl_token::UndeclTokenForm, impl super::decl_final::DeclFinalForm, impl super::decl_final::DeclFinalForm> {
        match &self.body {
            DeclareOwnedVariant::CodecZenohDeclKexpr(_b) => DeclareVariantForm::CodecZenohDeclKexpr(_b),
            DeclareOwnedVariant::CodecZenohUndeclKexpr(_b) => DeclareVariantForm::CodecZenohUndeclKexpr(_b),
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_b) => DeclareVariantForm::CodecZenohDeclSubscriber(_b),
            DeclareOwnedVariant::CodecZenohUndeclSubscriber(_b) => DeclareVariantForm::CodecZenohUndeclSubscriber(_b),
            DeclareOwnedVariant::CodecZenohDeclQueryable(_b) => DeclareVariantForm::CodecZenohDeclQueryable(_b),
            DeclareOwnedVariant::CodecZenohUndeclQueryable(_b) => DeclareVariantForm::CodecZenohUndeclQueryable(_b),
            DeclareOwnedVariant::CodecZenohDeclToken(_b) => DeclareVariantForm::CodecZenohDeclToken(_b),
            DeclareOwnedVariant::CodecZenohUndeclToken(_b) => DeclareVariantForm::CodecZenohUndeclToken(_b),
            DeclareOwnedVariant::CodecZenohDeclFinal(_b) => DeclareVariantForm::CodecZenohDeclFinal(_b),
            DeclareOwnedVariant::Default { tag, body } => DeclareVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        DeclareWire::write_printed(self, w)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for DeclareView<'a> {}

impl<'a> DeclareEnvelopeForm for DeclareView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
    fn interest_id(&self) -> Option<u64> {
        self.interest_id.as_option().copied()
    }
    fn extensions(&self) -> Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>> {
        self.extensions.as_option().map(|_l| _l.iter())
    }
}

impl<'a> DeclareForm for DeclareView<'a> {
    fn body(&self) -> DeclareVariantForm<'_, impl super::decl_kexpr::DeclKexprForm, impl super::undecl_kexpr::UndeclKexprForm, impl super::decl_subscriber::DeclSubscriberForm, impl super::undecl_subscriber::UndeclSubscriberForm, impl super::decl_queryable::DeclQueryableForm, impl super::undecl_queryable::UndeclQueryableForm, impl super::decl_token::DeclTokenForm, impl super::undecl_token::UndeclTokenForm, impl super::decl_final::DeclFinalForm, impl super::decl_final::DeclFinalForm> {
        match &self.body {
            DeclareViewVariant::CodecZenohDeclKexpr(_b) => DeclareVariantForm::CodecZenohDeclKexpr(_b),
            DeclareViewVariant::CodecZenohUndeclKexpr(_b) => DeclareVariantForm::CodecZenohUndeclKexpr(_b),
            DeclareViewVariant::CodecZenohDeclSubscriber(_b) => DeclareVariantForm::CodecZenohDeclSubscriber(_b),
            DeclareViewVariant::CodecZenohUndeclSubscriber(_b) => DeclareVariantForm::CodecZenohUndeclSubscriber(_b),
            DeclareViewVariant::CodecZenohDeclQueryable(_b) => DeclareVariantForm::CodecZenohDeclQueryable(_b),
            DeclareViewVariant::CodecZenohUndeclQueryable(_b) => DeclareVariantForm::CodecZenohUndeclQueryable(_b),
            DeclareViewVariant::CodecZenohDeclToken(_b) => DeclareVariantForm::CodecZenohDeclToken(_b),
            DeclareViewVariant::CodecZenohUndeclToken(_b) => DeclareVariantForm::CodecZenohUndeclToken(_b),
            DeclareViewVariant::CodecZenohDeclFinal(_b) => DeclareVariantForm::CodecZenohDeclFinal(_b),
            DeclareViewVariant::Default { tag, body } => DeclareVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        DeclareWire::write_printed(self, w)
    }
}

/// The codec `Declare` itself: what writes a form of its value (its value,
/// its view or its parts, [`DeclareParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeclareWire;

#[allow(dead_code)]
impl DeclareWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `Declare::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: DeclareForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The tag of the arm `src` holds ([`DeclareVariantForm::tag`]).
    pub fn tag_of<S: DeclareForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: DeclareForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        match src.body() {
            DeclareVariantForm::CodecZenohDeclKexpr(_b) => super::decl_kexpr::DeclKexprForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohUndeclKexpr(_b) => super::undecl_kexpr::UndeclKexprForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohDeclSubscriber(_b) => super::decl_subscriber::DeclSubscriberForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohUndeclSubscriber(_b) => super::undecl_subscriber::UndeclSubscriberForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohDeclQueryable(_b) => super::decl_queryable::DeclQueryableForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohUndeclQueryable(_b) => super::undecl_queryable::UndeclQueryableForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohDeclToken(_b) => super::decl_token::DeclTokenForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohUndeclToken(_b) => super::undecl_token::UndeclTokenForm::write_form(_b, w)?,
            DeclareVariantForm::CodecZenohDeclFinal(_b) => super::decl_final::DeclFinalForm::write_form(_b, w)?,
            DeclareVariantForm::Default { body: _b, .. } => super::decl_final::DeclFinalForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The writes [`Self::write_printed`] makes before the body of the arm
    /// `src` holds, over the fields they read, each handed in as `src`
    /// returned it: one copy for the values whose fields have these types,
    /// whatever arm each holds (docs/adr/0126).
    #[inline(never)]
    fn write_envelope<K: SceSink>(_s_header: u8, _s_interest_id: Option<u64>, _s_extensions: Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>>, w: &mut K) -> Result<(), K::Error> {
        let _k_extensions: usize = _s_extensions.clone().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = _s_interest_id.is_some();
        let _p_header_z_0: bool = _s_extensions.clone().is_some();
        let _c_header: u8 = (((_s_header & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        ::sce_forge_runtime::cold::put_u8(w, _c_header)?;
        if let Some(_v) = _s_interest_id {
            ::sce_forge_runtime::cold::put_vle(w, _v, 64)?;
        }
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
    pub fn size_of<S: DeclareForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += match src.body() {
            DeclareVariantForm::CodecZenohDeclKexpr(_b) => super::decl_kexpr::DeclKexprWire::size_of(_b),
            DeclareVariantForm::CodecZenohUndeclKexpr(_b) => super::undecl_kexpr::UndeclKexprWire::size_of(_b),
            DeclareVariantForm::CodecZenohDeclSubscriber(_b) => super::decl_subscriber::DeclSubscriberWire::size_of(_b),
            DeclareVariantForm::CodecZenohUndeclSubscriber(_b) => super::undecl_subscriber::UndeclSubscriberWire::size_of(_b),
            DeclareVariantForm::CodecZenohDeclQueryable(_b) => super::decl_queryable::DeclQueryableWire::size_of(_b),
            DeclareVariantForm::CodecZenohUndeclQueryable(_b) => super::undecl_queryable::UndeclQueryableWire::size_of(_b),
            DeclareVariantForm::CodecZenohDeclToken(_b) => super::decl_token::DeclTokenWire::size_of(_b),
            DeclareVariantForm::CodecZenohUndeclToken(_b) => super::undecl_token::UndeclTokenWire::size_of(_b),
            DeclareVariantForm::CodecZenohDeclFinal(_b) => super::decl_final::DeclFinalWire::size_of(_b),
            DeclareVariantForm::Default { body: _b, .. } => super::decl_final::DeclFinalWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohDeclKexpr`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_decl_kexpr<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_kexpr::DeclKexprParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_decl_kexpr(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_decl_kexpr`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_decl_kexpr<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_kexpr::DeclKexprParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::decl_kexpr::DeclKexprForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_decl_kexpr`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_decl_kexpr(src: &DeclareEnvelopeParts<'_>, body: &super::decl_kexpr::DeclKexprParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::decl_kexpr::DeclKexprWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohUndeclKexpr`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_undecl_kexpr<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_kexpr::UndeclKexprParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_undecl_kexpr(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_undecl_kexpr`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_undecl_kexpr<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_kexpr::UndeclKexprParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::undecl_kexpr::UndeclKexprForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_undecl_kexpr`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_undecl_kexpr(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_kexpr::UndeclKexprParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::undecl_kexpr::UndeclKexprWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohDeclSubscriber`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_decl_subscriber<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_subscriber::DeclSubscriberParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_decl_subscriber(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_decl_subscriber`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_decl_subscriber<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_subscriber::DeclSubscriberParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::decl_subscriber::DeclSubscriberForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_decl_subscriber`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_decl_subscriber(src: &DeclareEnvelopeParts<'_>, body: &super::decl_subscriber::DeclSubscriberParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::decl_subscriber::DeclSubscriberWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohUndeclSubscriber`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_undecl_subscriber<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_subscriber::UndeclSubscriberParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_undecl_subscriber(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_undecl_subscriber`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_undecl_subscriber<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_subscriber::UndeclSubscriberParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::undecl_subscriber::UndeclSubscriberForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_undecl_subscriber`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_undecl_subscriber(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_subscriber::UndeclSubscriberParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::undecl_subscriber::UndeclSubscriberWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohDeclQueryable`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_decl_queryable<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_queryable::DeclQueryableParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_decl_queryable(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_decl_queryable`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_decl_queryable<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_queryable::DeclQueryableParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::decl_queryable::DeclQueryableForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_decl_queryable`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_decl_queryable(src: &DeclareEnvelopeParts<'_>, body: &super::decl_queryable::DeclQueryableParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::decl_queryable::DeclQueryableWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohUndeclQueryable`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_undecl_queryable<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_queryable::UndeclQueryableParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_undecl_queryable(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_undecl_queryable`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_undecl_queryable<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_queryable::UndeclQueryableParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::undecl_queryable::UndeclQueryableForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_undecl_queryable`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_undecl_queryable(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_queryable::UndeclQueryableParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::undecl_queryable::UndeclQueryableWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohDeclToken`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_decl_token<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_token::DeclTokenParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_decl_token(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_decl_token`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_decl_token<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_token::DeclTokenParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::decl_token::DeclTokenForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_decl_token`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_decl_token(src: &DeclareEnvelopeParts<'_>, body: &super::decl_token::DeclTokenParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::decl_token::DeclTokenWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohUndeclToken`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_undecl_token<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_token::UndeclTokenParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_undecl_token(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_undecl_token`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_undecl_token<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_token::UndeclTokenParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::undecl_token::UndeclTokenForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_undecl_token`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_undecl_token(src: &DeclareEnvelopeParts<'_>, body: &super::undecl_token::UndeclTokenParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::undecl_token::UndeclTokenWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `DeclarePartsBody::CodecZenohDeclFinal`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_decl_final<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_final::DeclFinalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_decl_final(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_decl_final`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_decl_final<K: SceSink>(src: &DeclareEnvelopeParts<'_>, body: &super::decl_final::DeclFinalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::decl_final::DeclFinalForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_decl_final`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_decl_final(src: &DeclareEnvelopeParts<'_>, body: &super::decl_final::DeclFinalParts<'_>) -> usize {
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::decl_final::DeclFinalWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the default arm, whose tag is `tag`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<K: SceSink>(src: &DeclareEnvelopeParts<'_>, tag: DeclareUnknownTag, body: &super::decl_final::DeclFinalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, tag, body, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<K: SceSink>(src: &DeclareEnvelopeParts<'_>, tag: DeclareUnknownTag, body: &super::decl_final::DeclFinalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = tag;
        Self::write_envelope(src.header(), src.interest_id(), src.extensions(), w)?;
        super::decl_final::DeclFinalForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_default(src: &DeclareEnvelopeParts<'_>, tag: DeclareUnknownTag, body: &super::decl_final::DeclFinalParts<'_>) -> usize {
        let _ = tag;
        let mut _n: usize = 0;
        let _k_extensions: usize = src.extensions().map_or(0, |_l| _l.len());
        let _p_header_i_0: bool = src.interest_id().is_some();
        let _p_header_z_0: bool = src.extensions().is_some();
        let _c_header: u8 = (((src.header() & !0x20) | (u8::from(_p_header_i_0) << 5)) & !0x80) | (u8::from(_p_header_z_0) << 7);
        _n += 1;
        if let Some(_v) = src.interest_id() {
            _n += ::sce_forge_runtime::codec::vle_width(_v, 64);
        }
        if let Some(_v) = src.extensions() {
            for (_i, _e) in _v.enumerate() {
                _n += super::ext_entry::ExtEntryWire::size_of_in(&_e, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions));
            }
        }
        _n += super::decl_final::DeclFinalWire::size_of(body);
        _n
    }
}

impl<S: DeclareForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for DeclareWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as DeclareForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl DeclareWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: DeclareForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: DeclareForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as DeclareForm>::write_form(src, &mut sink)?;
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
/// What a read of `DeclareView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait DeclareHook<'f>: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::ext_entry::ExtEntryHook<'f> + super::decl_kexpr::DeclKexprHook<'f> + super::undecl_kexpr::UndeclKexprHook<'f> + super::decl_subscriber::DeclSubscriberHook<'f> + super::undecl_subscriber::UndeclSubscriberHook<'f> + super::decl_queryable::DeclQueryableHook<'f> + super::undecl_queryable::UndeclQueryableHook<'f> + super::decl_token::DeclTokenHook<'f> + super::undecl_token::UndeclTokenHook<'f> + super::decl_final::DeclFinalHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::ext_entry::ExtEntryHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::decl_kexpr::DeclKexprHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::undecl_kexpr::UndeclKexprHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::decl_subscriber::DeclSubscriberHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::undecl_subscriber::UndeclSubscriberHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::decl_queryable::DeclQueryableHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::undecl_queryable::UndeclQueryableHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::decl_token::DeclTokenHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::undecl_token::UndeclTokenHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::decl_final::DeclFinalHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::ext_entry::ExtEntryHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::decl_kexpr::DeclKexprHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::undecl_kexpr::UndeclKexprHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::decl_subscriber::DeclSubscriberHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::undecl_subscriber::UndeclSubscriberHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::decl_queryable::DeclQueryableHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::undecl_queryable::UndeclQueryableHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::decl_token::DeclTokenHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::undecl_token::UndeclTokenHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::decl_final::DeclFinalHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::ext_entry::ExtEntryHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::decl_kexpr::DeclKexprHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::undecl_kexpr::UndeclKexprHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::decl_subscriber::DeclSubscriberHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::undecl_subscriber::UndeclSubscriberHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::decl_queryable::DeclQueryableHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::undecl_queryable::UndeclQueryableHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::decl_token::DeclTokenHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::undecl_token::UndeclTokenHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::decl_final::DeclFinalHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::ext_entry::ExtEntryHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::decl_kexpr::DeclKexprHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::undecl_kexpr::UndeclKexprHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::decl_subscriber::DeclSubscriberHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::undecl_subscriber::UndeclSubscriberHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::decl_queryable::DeclQueryableHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::undecl_queryable::UndeclQueryableHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::decl_token::DeclTokenHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::undecl_token::UndeclTokenHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::decl_final::DeclFinalHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> DeclareHook<'f> for H where H: ::sce_forge_runtime::codec::ChainHook<'f, super::ext_entry::ExtEntryView<'f>> + super::ext_entry::ExtEntryHook<'f> + super::decl_kexpr::DeclKexprHook<'f> + super::undecl_kexpr::UndeclKexprHook<'f> + super::decl_subscriber::DeclSubscriberHook<'f> + super::undecl_subscriber::UndeclSubscriberHook<'f> + super::decl_queryable::DeclQueryableHook<'f> + super::undecl_queryable::UndeclQueryableHook<'f> + super::decl_token::DeclTokenHook<'f> + super::undecl_token::UndeclTokenHook<'f> + super::decl_final::DeclFinalHook<'f> {}

/// A `DeclareHook` as the hook the table of `DeclareView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct DeclareTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + DeclareHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for DeclareTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as DeclareHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as DeclareHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as DeclareHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as DeclareHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `Declare` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct DeclareWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for DeclareWalk {
    type Entry<'b> = DeclareView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        DeclareView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: DeclareHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for DeclareWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        DeclareView::read_with(_r, _h)
    }
}

/// The number each carrier of `Declare` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for DeclareView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.header),
            _ => 0,
        }
    }
}
// `DeclareView` is what a decode of `Declare` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `Declare` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `Declare::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum DeclareViewVariant<'a> {
    CodecZenohDeclKexpr(DeclKexprView<'a>),
    CodecZenohUndeclKexpr(UndeclKexprView<'a>),
    CodecZenohDeclSubscriber(DeclSubscriberView<'a>),
    CodecZenohUndeclSubscriber(UndeclSubscriberView<'a>),
    CodecZenohDeclQueryable(DeclQueryableView<'a>),
    CodecZenohUndeclQueryable(UndeclQueryableView<'a>),
    CodecZenohDeclToken(DeclTokenView<'a>),
    CodecZenohUndeclToken(UndeclTokenView<'a>),
    CodecZenohDeclFinal(DeclFinalView<'a>),
    Default {
        tag: DeclareUnknownTag,
        body: DeclFinalView<'a>,
    },
}

impl<'a> Default for DeclareViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohDeclFinal(DeclFinalView::default())
    }
}

/// The site the entries of the chain `extensions` are shown to a hook at
/// (docs/adr/0130), which a hook that tells its chains apart names rather
/// than spells (docs/adr/0199, D6).
pub const DECLARE_EXTENSIONS_SITE: ::sce_forge_runtime::codec::ChainSite = ::sce_forge_runtime::codec::ChainSite { codec: "declare", field: "extensions" };

/// How `extensions` reads its entries: the walk of every list of `ExtEntryView` that
/// carries nothing from one entry to the next.
#[allow(dead_code)]
pub type DeclareExtensionsWalk = super::ext_entry::ExtEntryWalk;

/// What the chain `extensions` admits is the admission other chains of its set
/// state alike, printed once in its entry codec's module (docs/adr/0225, D1).
///
/// How a view scans the chain `extensions` (docs/adr/0173): where it ends,
/// its depth and the bits of its entry's carrier that end it, as data the
/// runtime's one scan reads, handed beside the site its entries are shown to a
/// hook at.
static DECLARE_EXTENSIONS_SCAN: ::sce_forge_runtime::codec::ChainScanTable<&'static ::sce_forge_runtime::codec::ChainAdmit> = ::sce_forge_runtime::codec::ChainScanTable::new(
    ::sce_forge_runtime::codec::ChainTable::new(
        ::sce_forge_runtime::codec::ChainEnd::Flag,
        None,
        ::sce_forge_runtime::codec::Span::range(7, 1),
        &[],
        0,
    ),
    0,
).admitting(&super::shared_bodies::CHAIN_ADMIT_A85E52E045513ADA);
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct DeclareView<'a> {
    pub header: u8,
    pub interest_id: ::sce_forge_runtime::codec::Maybe<u64>,
    pub extensions: ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>,
    pub body: DeclareViewVariant<'a>,
}

impl<'a> Default for DeclareView<'a> {
    fn default() -> Self {
        Self {
            header: 0x1eu8,
            interest_id: Default::default(),
            extensions: Default::default(),
            body: DeclareViewVariant::default(),
        }
    }
}
#[allow(dead_code)]
impl<'a> DeclareView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`DeclareIn::decode`], held as a view. On success the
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
    pub fn read_with<H: DeclareHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        let mut _out = Self::default();
        Self::read_into_with(cursor, &mut _out, _hook);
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
    /// stands in `_out`, in place where `_out` holds that arm or a present
    /// body already, as a destination read into frame after frame does. An arm
    /// `_out` does not hold, or a gated body it holds none of, is first made
    /// holding its body's default, so each body is read by one call, and this
    /// is the one body of the view (docs/adr/0227, amendment of 2026-12-13).
    /// On a refusal `_out` holds what the reads made of the frame and is not
    /// to be read.
    pub fn read_into_with<H: DeclareHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
        let header = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let interest_id = if (header & 0x20u8) != 0 {
            let _v = ::sce_forge_runtime::cold::read_vle_u64(cursor);
            Some(_v)
        } else {
            None
        };
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryWalk, _, _, 0>(cursor, &DECLARE_EXTENSIONS_SCAN, DECLARE_EXTENSIONS_SITE, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, ::sce_forge_runtime::codec::Kept::nothing(), None);
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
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
            0u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohDeclKexpr(_)) {
                    _out.body = DeclareViewVariant::CodecZenohDeclKexpr(DeclKexprView::default());
                }
                if let DeclareViewVariant::CodecZenohDeclKexpr(_b) = &mut _out.body {
                    DeclKexprView::read_into_with(cursor, _b, _hook);
                }
            }
            1u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohUndeclKexpr(_)) {
                    _out.body = DeclareViewVariant::CodecZenohUndeclKexpr(UndeclKexprView::default());
                }
                if let DeclareViewVariant::CodecZenohUndeclKexpr(_b) = &mut _out.body {
                    UndeclKexprView::read_into_with(cursor, _b, _hook);
                }
            }
            2u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohDeclSubscriber(_)) {
                    _out.body = DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView::default());
                }
                if let DeclareViewVariant::CodecZenohDeclSubscriber(_b) = &mut _out.body {
                    DeclSubscriberView::read_into_with(cursor, _b, _hook);
                }
            }
            3u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohUndeclSubscriber(_)) {
                    _out.body = DeclareViewVariant::CodecZenohUndeclSubscriber(UndeclSubscriberView::default());
                }
                if let DeclareViewVariant::CodecZenohUndeclSubscriber(_b) = &mut _out.body {
                    UndeclSubscriberView::read_into_with(cursor, _b, _hook);
                }
            }
            4u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohDeclQueryable(_)) {
                    _out.body = DeclareViewVariant::CodecZenohDeclQueryable(DeclQueryableView::default());
                }
                if let DeclareViewVariant::CodecZenohDeclQueryable(_b) = &mut _out.body {
                    DeclQueryableView::read_into_with(cursor, _b, _hook);
                }
            }
            5u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohUndeclQueryable(_)) {
                    _out.body = DeclareViewVariant::CodecZenohUndeclQueryable(UndeclQueryableView::default());
                }
                if let DeclareViewVariant::CodecZenohUndeclQueryable(_b) = &mut _out.body {
                    UndeclQueryableView::read_into_with(cursor, _b, _hook);
                }
            }
            6u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohDeclToken(_)) {
                    _out.body = DeclareViewVariant::CodecZenohDeclToken(DeclTokenView::default());
                }
                if let DeclareViewVariant::CodecZenohDeclToken(_b) = &mut _out.body {
                    DeclTokenView::read_into_with(cursor, _b, _hook);
                }
            }
            7u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohUndeclToken(_)) {
                    _out.body = DeclareViewVariant::CodecZenohUndeclToken(UndeclTokenView::default());
                }
                if let DeclareViewVariant::CodecZenohUndeclToken(_b) = &mut _out.body {
                    UndeclTokenView::read_into_with(cursor, _b, _hook);
                }
            }
            26u8 => {
                if !matches!(_out.body, DeclareViewVariant::CodecZenohDeclFinal(_)) {
                    _out.body = DeclareViewVariant::CodecZenohDeclFinal(DeclFinalView::default());
                }
                if let DeclareViewVariant::CodecZenohDeclFinal(_b) = &mut _out.body {
                    DeclFinalView::read_into_with(cursor, _b, _hook);
                }
            }
            other => {
                if let DeclareViewVariant::Default { tag: _t, .. } = &mut _out.body {
                    *_t = DeclareUnknownTag(other);
                } else {
                    _out.body = DeclareViewVariant::Default {
                        tag: DeclareUnknownTag(other),
                        body: DeclFinalView::default(),
                    };
                }
                if let DeclareViewVariant::Default { body: _b, .. } = &mut _out.body {
                    DeclFinalView::read_into_with(cursor, _b, _hook);
                }
            }
        }
        _out.header = header;
        _out.interest_id = interest_id.into();
        _out.extensions = extensions.into();

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: DeclareHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`DeclareIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut DeclareIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: DeclareLentStorage {
        _out.header = self.header;
        _out.interest_id = self.interest_id.clone();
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
            DeclareViewVariant::CodecZenohDeclKexpr(_b) => {
                _out.body = DeclareVariantIn::CodecZenohDeclKexpr(Default::default());
                if let DeclareVariantIn::CodecZenohDeclKexpr(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohUndeclKexpr(_b) => {
                _out.body = DeclareVariantIn::CodecZenohUndeclKexpr(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclKexpr(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohDeclSubscriber(_b) => {
                _out.body = DeclareVariantIn::CodecZenohDeclSubscriber(Default::default());
                if let DeclareVariantIn::CodecZenohDeclSubscriber(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohUndeclSubscriber(_b) => {
                _out.body = DeclareVariantIn::CodecZenohUndeclSubscriber(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclSubscriber(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohDeclQueryable(_b) => {
                _out.body = DeclareVariantIn::CodecZenohDeclQueryable(Default::default());
                if let DeclareVariantIn::CodecZenohDeclQueryable(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohUndeclQueryable(_b) => {
                _out.body = DeclareVariantIn::CodecZenohUndeclQueryable(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclQueryable(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohDeclToken(_b) => {
                _out.body = DeclareVariantIn::CodecZenohDeclToken(Default::default());
                if let DeclareVariantIn::CodecZenohDeclToken(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohUndeclToken(_b) => {
                _out.body = DeclareVariantIn::CodecZenohUndeclToken(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclToken(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::CodecZenohDeclFinal(_b) => {
                _out.body = DeclareVariantIn::CodecZenohDeclFinal(Default::default());
                if let DeclareVariantIn::CodecZenohDeclFinal(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            DeclareViewVariant::Default { tag, body } => {
                _out.body = DeclareVariantIn::Default {
                    tag: *tag,
                    body: Default::default(),
                };
                if let DeclareVariantIn::Default { body: _o, .. } = &mut _out.body {
                    body.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`DeclareIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        DeclareWire::encode_form(self, w)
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

    pub fn i(&self) -> bool {
        (self.header & 0x20) != 0
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

// ── Owned projection (storage-parameterised native form) ─────────────
// `Declare<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `DeclareOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `DeclareOwned<Heap>` holds growable
// containers with the declared capacities advisory, `DeclareOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `DeclareOwned` alone is the build's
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
// `let v: DeclareOwned = DeclareOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> DeclareVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: DeclareLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: DeclareFrom<'a>>(self) -> Result<DeclareOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohDeclKexpr(_b) => DeclareOwnedVariant::CodecZenohDeclKexpr(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohUndeclKexpr(_b) => DeclareOwnedVariant::CodecZenohUndeclKexpr(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohDeclSubscriber(_b) => DeclareOwnedVariant::CodecZenohDeclSubscriber(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohUndeclSubscriber(_b) => DeclareOwnedVariant::CodecZenohUndeclSubscriber(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohDeclQueryable(_b) => DeclareOwnedVariant::CodecZenohDeclQueryable(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohUndeclQueryable(_b) => DeclareOwnedVariant::CodecZenohUndeclQueryable(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohDeclToken(_b) => DeclareOwnedVariant::CodecZenohDeclToken(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohUndeclToken(_b) => DeclareOwnedVariant::CodecZenohUndeclToken(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohDeclFinal(_b) => DeclareOwnedVariant::CodecZenohDeclFinal(_b.try_into_owned_in::<S>()?),
            Self::Default { tag, body } => DeclareOwnedVariant::Default { tag, body: body.try_into_owned_in::<S>()? },
        })
    }
}

#[allow(dead_code)]
impl<S: DeclareStorage> DeclareOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn try_as_borrowed(&self) -> Result<DeclareVariantIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut DeclareVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        match self {
            DeclareOwnedVariant::CodecZenohDeclKexpr(_b) => {
                *_out = DeclareVariantIn::CodecZenohDeclKexpr(Default::default());
                if let DeclareVariantIn::CodecZenohDeclKexpr(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohUndeclKexpr(_b) => {
                *_out = DeclareVariantIn::CodecZenohUndeclKexpr(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclKexpr(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_b) => {
                *_out = DeclareVariantIn::CodecZenohDeclSubscriber(Default::default());
                if let DeclareVariantIn::CodecZenohDeclSubscriber(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohUndeclSubscriber(_b) => {
                *_out = DeclareVariantIn::CodecZenohUndeclSubscriber(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclSubscriber(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohDeclQueryable(_b) => {
                *_out = DeclareVariantIn::CodecZenohDeclQueryable(Default::default());
                if let DeclareVariantIn::CodecZenohDeclQueryable(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohUndeclQueryable(_b) => {
                *_out = DeclareVariantIn::CodecZenohUndeclQueryable(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclQueryable(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohDeclToken(_b) => {
                *_out = DeclareVariantIn::CodecZenohDeclToken(Default::default());
                if let DeclareVariantIn::CodecZenohDeclToken(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohUndeclToken(_b) => {
                *_out = DeclareVariantIn::CodecZenohUndeclToken(Default::default());
                if let DeclareVariantIn::CodecZenohUndeclToken(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::CodecZenohDeclFinal(_b) => {
                *_out = DeclareVariantIn::CodecZenohDeclFinal(Default::default());
                if let DeclareVariantIn::CodecZenohDeclFinal(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            DeclareOwnedVariant::Default { tag, body } => {
                *_out = DeclareVariantIn::Default { tag: *tag, body: Default::default() };
                if let DeclareVariantIn::Default { body: _o, .. } = _out {
                    body.try_as_borrowed_into(_o)?;
                }
            }
        }
        Ok(())
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `Declare<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> DeclareIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: DeclareLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`DeclareOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: DeclareFrom<'a>>(self) -> Result<DeclareOwned<S>, CodecError> {
        Ok(DeclareOwned {
            header: self.header,
            interest_id: self.interest_id,
            extensions: ::sce_forge_runtime::codec::try_collect_optional(self.extensions, |_e| _e.try_into_owned_in::<S>())?,
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: DeclareStorage> DeclareOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<DeclareIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut DeclareIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        _out.header = self.header;
        _out.interest_id = self.interest_id.clone();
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
    pub fn transcode_in<D: for<'x> DeclareFrom<'x>>(&self) -> Result<DeclareOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

/// What the origin projection of `Declare` asks of a storage profile
/// beside DeclareStorage: that it is an origin profile, and
/// that each byte string and text of `Declare` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait DeclareOrigin: DeclareStorage + ::sce_forge_runtime::codec::OriginStorage + super::ext_entry::ExtEntryOrigin + super::decl_final::DeclFinalOrigin + super::decl_kexpr::DeclKexprOrigin + super::undecl_kexpr::UndeclKexprOrigin + super::decl_subscriber::DeclSubscriberOrigin + super::decl_queryable::DeclQueryableOrigin + super::decl_token::DeclTokenOrigin + super::undecl_subscriber::UndeclSubscriberOrigin + super::undecl_queryable::UndeclQueryableOrigin + super::undecl_token::UndeclTokenOrigin {}

impl<S: DeclareStorage + ::sce_forge_runtime::codec::OriginStorage + super::ext_entry::ExtEntryOrigin + super::decl_final::DeclFinalOrigin + super::decl_kexpr::DeclKexprOrigin + super::undecl_kexpr::UndeclKexprOrigin + super::decl_subscriber::DeclSubscriberOrigin + super::decl_queryable::DeclQueryableOrigin + super::decl_token::DeclTokenOrigin + super::undecl_subscriber::UndeclSubscriberOrigin + super::undecl_queryable::UndeclQueryableOrigin + super::undecl_token::UndeclTokenOrigin> DeclareOrigin for S {}

#[allow(dead_code)]
impl<'a, D> DeclareVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: DeclareLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: DeclareOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<DeclareOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohDeclKexpr(_b) => DeclareOwnedVariant::CodecZenohDeclKexpr(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohUndeclKexpr(_b) => DeclareOwnedVariant::CodecZenohUndeclKexpr(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohDeclSubscriber(_b) => DeclareOwnedVariant::CodecZenohDeclSubscriber(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohUndeclSubscriber(_b) => DeclareOwnedVariant::CodecZenohUndeclSubscriber(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohDeclQueryable(_b) => DeclareOwnedVariant::CodecZenohDeclQueryable(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohUndeclQueryable(_b) => DeclareOwnedVariant::CodecZenohUndeclQueryable(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohDeclToken(_b) => DeclareOwnedVariant::CodecZenohDeclToken(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohUndeclToken(_b) => DeclareOwnedVariant::CodecZenohUndeclToken(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohDeclFinal(_b) => DeclareOwnedVariant::CodecZenohDeclFinal(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default { tag, body } => DeclareOwnedVariant::Default { tag, body: body.try_into_owned_in_origin::<S>(origin)? },
        })
    }
}

#[allow(dead_code)]
impl<'a, D> DeclareIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: DeclareLentStorage {
    /// Project this borrowed view into an owned [`DeclareOwned`]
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
    pub fn try_into_owned_in_origin<S: DeclareOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<DeclareOwned<S>, CodecError> {
        Ok(DeclareOwned {
            header: self.header,
            interest_id: self.interest_id,
            extensions: ::sce_forge_runtime::codec::try_collect_optional(self.extensions, |_e| _e.try_into_owned_in_origin::<S>(origin))?,
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}