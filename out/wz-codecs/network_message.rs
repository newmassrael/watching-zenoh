// SCE-MAP: network_message:28 :: _forge_body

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

use super::interest::InterestView;
#[cfg(feature = "codec-response-final")]
use super::response_final::ResponseFinalView;
#[cfg(feature = "codec-response")]
use super::response::ResponseView;
#[cfg(feature = "codec-request")]
use super::request::RequestView;
#[cfg(feature = "codec-push")]
use super::push::PushView;
#[cfg(feature = "codec-declare")]
use super::declare::DeclareView;
use super::oam::OamView;

/// A tag `NetworkMessage` names no arm for, which its default arm holds: a
/// value inside the 5 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct NetworkMessageUnknownTag(u8);

#[allow(dead_code)]
impl NetworkMessageUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits or
    /// is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            25..=31 => None,
            _ if tag > 31 => None,
            _ => Some(Self(tag)),
        }
    }

    /// The tag.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl ::sce_forge_runtime::codec::UnknownTag for NetworkMessageUnknownTag {
    const SPACE: ::sce_forge_runtime::codec::TagSpace =
        ::sce_forge_runtime::codec::TagSpace::new(31, &[(25, 31)]);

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
use super::interest::InterestOwned;
#[cfg(feature = "codec-response-final")]
use super::response_final::ResponseFinalOwned;
#[cfg(feature = "codec-response")]
use super::response::ResponseOwned;
#[cfg(feature = "codec-request")]
use super::request::RequestOwned;
#[cfg(feature = "codec-push")]
use super::push::PushOwned;
#[cfg(feature = "codec-declare")]
use super::declare::DeclareOwned;
use super::oam::OamOwned;
#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1: super::response_final::ResponseFinalStorage {}

#[cfg(feature = "codec-response-final")]
impl<S: super::response_final::ResponseFinalStorage> NetworkMessageGatedChild1 for S {}

#[cfg(not(feature = "codec-response-final"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1 {}

#[cfg(not(feature = "codec-response-final"))]
impl<S> NetworkMessageGatedChild1 for S {}

#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Lent: super::response_final::ResponseFinalLentStorage {}

#[cfg(feature = "codec-response-final")]
impl<S: super::response_final::ResponseFinalLentStorage> NetworkMessageGatedChild1Lent for S {}

#[cfg(not(feature = "codec-response-final"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Lent {}

#[cfg(not(feature = "codec-response-final"))]
impl<S> NetworkMessageGatedChild1Lent for S {}

#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1From<'f>: super::response_final::ResponseFinalFrom<'f> {}

#[cfg(feature = "codec-response-final")]
impl<'f, S: super::response_final::ResponseFinalFrom<'f>> NetworkMessageGatedChild1From<'f> for S {}

#[cfg(not(feature = "codec-response-final"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1From<'f> {}

#[cfg(not(feature = "codec-response-final"))]
impl<S> NetworkMessageGatedChild1From<'_> for S {}

#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Stated: super::response_final::ResponseFinalStated {}

#[cfg(feature = "codec-response-final")]
impl<S: super::response_final::ResponseFinalStated> NetworkMessageGatedChild1Stated for S {}

#[cfg(not(feature = "codec-response-final"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Stated {}

#[cfg(not(feature = "codec-response-final"))]
impl<S> NetworkMessageGatedChild1Stated for S {}

#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Write: super::response_final::ResponseFinalWrite {}

#[cfg(feature = "codec-response-final")]
impl<S: super::response_final::ResponseFinalWrite> NetworkMessageGatedChild1Write for S {}

#[cfg(not(feature = "codec-response-final"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Write {}

#[cfg(not(feature = "codec-response-final"))]
impl<S> NetworkMessageGatedChild1Write for S {}

#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2: super::response::ResponseStorage {}

#[cfg(feature = "codec-response")]
impl<S: super::response::ResponseStorage> NetworkMessageGatedChild2 for S {}

#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2 {}

#[cfg(not(feature = "codec-response"))]
impl<S> NetworkMessageGatedChild2 for S {}

#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Lent: super::response::ResponseLentStorage {}

#[cfg(feature = "codec-response")]
impl<S: super::response::ResponseLentStorage> NetworkMessageGatedChild2Lent for S {}

#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Lent {}

#[cfg(not(feature = "codec-response"))]
impl<S> NetworkMessageGatedChild2Lent for S {}

#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2From<'f>: super::response::ResponseFrom<'f> {}

#[cfg(feature = "codec-response")]
impl<'f, S: super::response::ResponseFrom<'f>> NetworkMessageGatedChild2From<'f> for S {}

#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2From<'f> {}

#[cfg(not(feature = "codec-response"))]
impl<S> NetworkMessageGatedChild2From<'_> for S {}

#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Stated: super::response::ResponseStated {}

#[cfg(feature = "codec-response")]
impl<S: super::response::ResponseStated> NetworkMessageGatedChild2Stated for S {}

#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Stated {}

#[cfg(not(feature = "codec-response"))]
impl<S> NetworkMessageGatedChild2Stated for S {}

#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Write: super::response::ResponseWrite {}

#[cfg(feature = "codec-response")]
impl<S: super::response::ResponseWrite> NetworkMessageGatedChild2Write for S {}

#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Write {}

#[cfg(not(feature = "codec-response"))]
impl<S> NetworkMessageGatedChild2Write for S {}

#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3: super::request::RequestStorage {}

#[cfg(feature = "codec-request")]
impl<S: super::request::RequestStorage> NetworkMessageGatedChild3 for S {}

#[cfg(not(feature = "codec-request"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3 {}

#[cfg(not(feature = "codec-request"))]
impl<S> NetworkMessageGatedChild3 for S {}

#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Lent: super::request::RequestLentStorage {}

#[cfg(feature = "codec-request")]
impl<S: super::request::RequestLentStorage> NetworkMessageGatedChild3Lent for S {}

#[cfg(not(feature = "codec-request"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Lent {}

#[cfg(not(feature = "codec-request"))]
impl<S> NetworkMessageGatedChild3Lent for S {}

#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3From<'f>: super::request::RequestFrom<'f> {}

#[cfg(feature = "codec-request")]
impl<'f, S: super::request::RequestFrom<'f>> NetworkMessageGatedChild3From<'f> for S {}

#[cfg(not(feature = "codec-request"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3From<'f> {}

#[cfg(not(feature = "codec-request"))]
impl<S> NetworkMessageGatedChild3From<'_> for S {}

#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Stated: super::request::RequestStated {}

#[cfg(feature = "codec-request")]
impl<S: super::request::RequestStated> NetworkMessageGatedChild3Stated for S {}

#[cfg(not(feature = "codec-request"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Stated {}

#[cfg(not(feature = "codec-request"))]
impl<S> NetworkMessageGatedChild3Stated for S {}

#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Write: super::request::RequestWrite {}

#[cfg(feature = "codec-request")]
impl<S: super::request::RequestWrite> NetworkMessageGatedChild3Write for S {}

#[cfg(not(feature = "codec-request"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Write {}

#[cfg(not(feature = "codec-request"))]
impl<S> NetworkMessageGatedChild3Write for S {}

#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4: super::push::PushStorage {}

#[cfg(feature = "codec-push")]
impl<S: super::push::PushStorage> NetworkMessageGatedChild4 for S {}

#[cfg(not(feature = "codec-push"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4 {}

#[cfg(not(feature = "codec-push"))]
impl<S> NetworkMessageGatedChild4 for S {}

#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Lent: super::push::PushLentStorage {}

#[cfg(feature = "codec-push")]
impl<S: super::push::PushLentStorage> NetworkMessageGatedChild4Lent for S {}

#[cfg(not(feature = "codec-push"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Lent {}

#[cfg(not(feature = "codec-push"))]
impl<S> NetworkMessageGatedChild4Lent for S {}

#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4From<'f>: super::push::PushFrom<'f> {}

#[cfg(feature = "codec-push")]
impl<'f, S: super::push::PushFrom<'f>> NetworkMessageGatedChild4From<'f> for S {}

#[cfg(not(feature = "codec-push"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4From<'f> {}

#[cfg(not(feature = "codec-push"))]
impl<S> NetworkMessageGatedChild4From<'_> for S {}

#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Stated: super::push::PushStated {}

#[cfg(feature = "codec-push")]
impl<S: super::push::PushStated> NetworkMessageGatedChild4Stated for S {}

#[cfg(not(feature = "codec-push"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Stated {}

#[cfg(not(feature = "codec-push"))]
impl<S> NetworkMessageGatedChild4Stated for S {}

#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Write: super::push::PushWrite {}

#[cfg(feature = "codec-push")]
impl<S: super::push::PushWrite> NetworkMessageGatedChild4Write for S {}

#[cfg(not(feature = "codec-push"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Write {}

#[cfg(not(feature = "codec-push"))]
impl<S> NetworkMessageGatedChild4Write for S {}

#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5: super::declare::DeclareStorage {}

#[cfg(feature = "codec-declare")]
impl<S: super::declare::DeclareStorage> NetworkMessageGatedChild5 for S {}

#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5 {}

#[cfg(not(feature = "codec-declare"))]
impl<S> NetworkMessageGatedChild5 for S {}

#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Lent: super::declare::DeclareLentStorage {}

#[cfg(feature = "codec-declare")]
impl<S: super::declare::DeclareLentStorage> NetworkMessageGatedChild5Lent for S {}

#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Lent {}

#[cfg(not(feature = "codec-declare"))]
impl<S> NetworkMessageGatedChild5Lent for S {}

#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5From<'f>: super::declare::DeclareFrom<'f> {}

#[cfg(feature = "codec-declare")]
impl<'f, S: super::declare::DeclareFrom<'f>> NetworkMessageGatedChild5From<'f> for S {}

#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5From<'f> {}

#[cfg(not(feature = "codec-declare"))]
impl<S> NetworkMessageGatedChild5From<'_> for S {}

#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Stated: super::declare::DeclareStated {}

#[cfg(feature = "codec-declare")]
impl<S: super::declare::DeclareStated> NetworkMessageGatedChild5Stated for S {}

#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Stated {}

#[cfg(not(feature = "codec-declare"))]
impl<S> NetworkMessageGatedChild5Stated for S {}

#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Write: super::declare::DeclareWrite {}

#[cfg(feature = "codec-declare")]
impl<S: super::declare::DeclareWrite> NetworkMessageGatedChild5Write for S {}

#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Write {}

#[cfg(not(feature = "codec-declare"))]
impl<S> NetworkMessageGatedChild5Write for S {}

/// What `NetworkMessageIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait NetworkMessageStorage: ::core::fmt::Debug + Clone + PartialEq + super::interest::InterestStorage + NetworkMessageGatedChild1 + NetworkMessageGatedChild2 + NetworkMessageGatedChild3 + NetworkMessageGatedChild4 + NetworkMessageGatedChild5 + super::oam::OamStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::interest::InterestStorage + NetworkMessageGatedChild1 + NetworkMessageGatedChild2 + NetworkMessageGatedChild3 + NetworkMessageGatedChild4 + NetworkMessageGatedChild5 + super::oam::OamStorage> NetworkMessageStorage for S {}

/// What `NetworkMessageIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `NetworkMessage` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait NetworkMessageLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::interest::InterestLentStorage + NetworkMessageGatedChild1Lent + NetworkMessageGatedChild2Lent + NetworkMessageGatedChild3Lent + NetworkMessageGatedChild4Lent + NetworkMessageGatedChild5Lent + super::oam::OamLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::interest::InterestLentStorage + NetworkMessageGatedChild1Lent + NetworkMessageGatedChild2Lent + NetworkMessageGatedChild3Lent + NetworkMessageGatedChild4Lent + NetworkMessageGatedChild5Lent + super::oam::OamLentStorage> NetworkMessageLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside NetworkMessageStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (NetworkMessageStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait NetworkMessageFrom<'f>: NetworkMessageStorage + super::interest::InterestFrom<'f> + NetworkMessageGatedChild1From<'f> + NetworkMessageGatedChild2From<'f> + NetworkMessageGatedChild3From<'f> + NetworkMessageGatedChild4From<'f> + NetworkMessageGatedChild5From<'f> + super::oam::OamFrom<'f> {
    /// Read a `NetworkMessageIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> NetworkMessageIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut NetworkMessageIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: NetworkMessageStorage + super::interest::InterestFrom<'f> + NetworkMessageGatedChild1From<'f> + NetworkMessageGatedChild2From<'f> + NetworkMessageGatedChild3From<'f> + NetworkMessageGatedChild4From<'f> + NetworkMessageGatedChild5From<'f> + super::oam::OamFrom<'f>> NetworkMessageFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> NetworkMessageIn<S> {
        NetworkMessageIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut NetworkMessageIn<S>) {
        NetworkMessageIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `NetworkMessageIn`, or of a codec it holds, asks of a
/// storage profile beside NetworkMessageStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait NetworkMessageStated: NetworkMessageStorage + ::sce_forge_runtime::table::StatedProfile + super::interest::InterestStated + NetworkMessageGatedChild1Stated + NetworkMessageGatedChild2Stated + NetworkMessageGatedChild3Stated + NetworkMessageGatedChild4Stated + NetworkMessageGatedChild5Stated + super::oam::OamStated {}

impl<S: NetworkMessageStorage + ::sce_forge_runtime::table::StatedProfile + super::interest::InterestStated + NetworkMessageGatedChild1Stated + NetworkMessageGatedChild2Stated + NetworkMessageGatedChild3Stated + NetworkMessageGatedChild4Stated + NetworkMessageGatedChild5Stated + super::oam::OamStated> NetworkMessageStated for S {}

/// What an encode of `NetworkMessageIn` asks of a storage profile beside
/// NetworkMessageStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (NetworkMessageStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait NetworkMessageWrite: NetworkMessageStorage + super::interest::InterestWrite + NetworkMessageGatedChild1Write + NetworkMessageGatedChild2Write + NetworkMessageGatedChild3Write + NetworkMessageGatedChild4Write + NetworkMessageGatedChild5Write + super::oam::OamWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &NetworkMessageIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: NetworkMessageStorage + super::interest::InterestWrite + NetworkMessageGatedChild1Write + NetworkMessageGatedChild2Write + NetworkMessageGatedChild3Write + NetworkMessageGatedChild4Write + NetworkMessageGatedChild5Write + super::oam::OamWrite> NetworkMessageWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &NetworkMessageIn<S>, w: &mut K) -> Result<(), K::Error> {
        NetworkMessageWire::write_printed(value, w)
    }
}
// `NetworkMessageIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `NetworkMessage<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `NetworkMessageOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkMessageIn<S: NetworkMessageStorage> {
    pub body: NetworkMessageVariantIn<S>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `NetworkMessageIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type NetworkMessageOwned<S> = NetworkMessageIn<S>;

impl<S: NetworkMessageStorage> Default for NetworkMessageIn<S> {
    fn default() -> Self {
        Self {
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
pub enum NetworkMessageVariantIn<S: NetworkMessageStorage> {
    CodecZenohInterest(InterestOwned<S>),
    #[cfg(feature = "codec-response-final")]
    CodecZenohResponseFinal(ResponseFinalOwned<S>),
    #[cfg(feature = "codec-response")]
    CodecZenohResponse(ResponseOwned<S>),
    #[cfg(feature = "codec-request")]
    CodecZenohRequest(RequestOwned<S>),
    #[cfg(feature = "codec-push")]
    CodecZenohPush(PushOwned<S>),
    #[cfg(feature = "codec-declare")]
    CodecZenohDeclare(DeclareOwned<S>),
    CodecZenohOam(OamOwned<S>),
    Default {
        tag: NetworkMessageUnknownTag,
        body: OamOwned<S>,
    },
}


#[allow(dead_code)]
pub type NetworkMessageOwnedVariant<S> = NetworkMessageVariantIn<S>;

impl<S: NetworkMessageStorage> Default for NetworkMessageVariantIn<S> {
    fn default() -> Self {
        // RFC variant-default-uniformity: pick the declared default
        // arm (`<sce:arm default="true"/>`) so a freshly-constructed
        // envelope round-trips byte-exactly through `encode() ->
        // decode()` — pairs with the inner codec's `<sce:flag value=>`
        // -baked `Default::default()` to close the dispatch loop.
        Self::CodecZenohOam(OamOwned::<S>::default())
    }
}

// `NetworkMessage` is not a table of its value's layout (docs/adr/0180, D1):
// its variant's tag is a byte its arm's body reads again, which no table states, so every build reads and writes it by its printed body.

// `NetworkMessage` by the size model (docs/adr/0203): printed: no table states it, since its variant's tag is a byte its arm's body reads again, which no table states.

#[allow(dead_code)]
impl<S: NetworkMessageStorage> NetworkMessageIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: NetworkMessageFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: NetworkMessageFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: NetworkMessageFrom<'f> {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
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
            25u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageVariantIn::CodecZenohInterest(_)) {
                    _out.body = NetworkMessageVariantIn::CodecZenohInterest(InterestOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohInterest(_b) = &mut _out.body {
                    InterestOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(feature = "codec-response-final")]
            26u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageVariantIn::CodecZenohResponseFinal(_)) {
                    _out.body = NetworkMessageVariantIn::CodecZenohResponseFinal(ResponseFinalOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohResponseFinal(_b) = &mut _out.body {
                    ResponseFinalOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-response-final"))]
            26u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-response")]
            27u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageVariantIn::CodecZenohResponse(_)) {
                    _out.body = NetworkMessageVariantIn::CodecZenohResponse(ResponseOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohResponse(_b) = &mut _out.body {
                    ResponseOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-response"))]
            27u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-request")]
            28u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageVariantIn::CodecZenohRequest(_)) {
                    _out.body = NetworkMessageVariantIn::CodecZenohRequest(RequestOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohRequest(_b) = &mut _out.body {
                    RequestOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-request"))]
            28u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-push")]
            29u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageVariantIn::CodecZenohPush(_)) {
                    _out.body = NetworkMessageVariantIn::CodecZenohPush(PushOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohPush(_b) = &mut _out.body {
                    PushOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-push"))]
            29u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-declare")]
            30u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageVariantIn::CodecZenohDeclare(_)) {
                    _out.body = NetworkMessageVariantIn::CodecZenohDeclare(DeclareOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohDeclare(_b) = &mut _out.body {
                    DeclareOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-declare"))]
            30u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            31u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageVariantIn::CodecZenohOam(_)) {
                    _out.body = NetworkMessageVariantIn::CodecZenohOam(OamOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohOam(_b) = &mut _out.body {
                    OamOwned::<S>::read_into(cursor, _b);
                }
            }
            other => {
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = NetworkMessageUnknownTag(other);
                } else {
                    _out.body = NetworkMessageVariantIn::Default {
                        tag: NetworkMessageUnknownTag(other),
                        body: OamOwned::<S>::default(),
                    };
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::Default { body: _b, .. } = &mut _out.body {
                    OamOwned::<S>::read_into(cursor, _b);
                }
            }
        }

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: NetworkMessageFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: NetworkMessageWrite {
        NetworkMessageWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: NetworkMessageWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `NetworkMessage`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `NetworkMessage` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum NetworkMessageVariantForm<'s, A0: ?Sized, #[cfg(feature = "codec-response-final")] A1: ?Sized, #[cfg(feature = "codec-response")] A2: ?Sized, #[cfg(feature = "codec-request")] A3: ?Sized, #[cfg(feature = "codec-push")] A4: ?Sized, #[cfg(feature = "codec-declare")] A5: ?Sized, A6: ?Sized, D: ?Sized> {
    CodecZenohInterest(&'s A0),
    #[cfg(feature = "codec-response-final")]
    CodecZenohResponseFinal(&'s A1),
    #[cfg(feature = "codec-response")]
    CodecZenohResponse(&'s A2),
    #[cfg(feature = "codec-request")]
    CodecZenohRequest(&'s A3),
    #[cfg(feature = "codec-push")]
    CodecZenohPush(&'s A4),
    #[cfg(feature = "codec-declare")]
    CodecZenohDeclare(&'s A5),
    CodecZenohOam(&'s A6),
    Default { tag: NetworkMessageUnknownTag, body: &'s D },
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A3: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A3, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A3: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A3, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A3, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A3, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A2, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A3, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A3, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A3, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A3, A4, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> NetworkMessageVariantForm<'s, A0, A1, A2, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohInterest(_) => 25,
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_) => 26,
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_) => 27,
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_) => 28,
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_) => 29,
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_) => 30,
            Self::CodecZenohOam(_) => 31,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `NetworkMessage` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`NetworkMessageWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`NetworkMessageSource`], by filling the
/// parts ([`NetworkMessageParts::of`]).
#[doc(hidden)]
pub trait NetworkMessageEnvelopeForm: ::sce_forge_runtime::__private::Form {
}

/// The forms of `NetworkMessage` its printed body writes: their fields
/// ([`NetworkMessageEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`NetworkMessageSource`], by filling the
/// parts ([`NetworkMessageParts::of`]).
#[doc(hidden)]
pub trait NetworkMessageForm: NetworkMessageEnvelopeForm {
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm>;
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: NetworkMessageEnvelopeForm + ?Sized> NetworkMessageEnvelopeForm for &T {
}

impl<T: NetworkMessageForm + ?Sized> NetworkMessageForm for &T {
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        (**self).body()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `NetworkMessage` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`NetworkMessageParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait NetworkMessageEnvelopeSource {
}

/// What a value of `NetworkMessage` says: its presented fields ([`NetworkMessageEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait NetworkMessageSource: NetworkMessageEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> NetworkMessagePartsBody<'_>;
}

/// The arm of `NetworkMessage`'s variant that [`NetworkMessageParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum NetworkMessagePartsBody<'a> {
    CodecZenohInterest(super::interest::InterestParts<'a>) = 0,
    #[cfg(feature = "codec-response-final")]
    CodecZenohResponseFinal(super::response_final::ResponseFinalParts<'a>) = 1,
    #[cfg(feature = "codec-response")]
    CodecZenohResponse(super::response::ResponseParts<'a>) = 2,
    #[cfg(feature = "codec-request")]
    CodecZenohRequest(super::request::RequestParts<'a>) = 3,
    #[cfg(feature = "codec-push")]
    CodecZenohPush(super::push::PushParts<'a>) = 4,
    #[cfg(feature = "codec-declare")]
    CodecZenohDeclare(super::declare::DeclareParts<'a>) = 5,
    CodecZenohOam(super::oam::OamParts<'a>) = 6,
    /// The tag the grammar could not name, and the body it holds.
    Default { tag: NetworkMessageUnknownTag, body: super::oam::OamParts<'a> } = 7,
}

/// A value of `NetworkMessage` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct NetworkMessageParts<'a> {
    /// The arm of the variant this value holds.
    pub body: NetworkMessagePartsBody<'a>,
}

/// The fields of [`NetworkMessageParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct NetworkMessageEnvelopeParts {
}

impl<'a> ::sce_forge_runtime::__private::Form for NetworkMessageParts<'a> {}

impl ::sce_forge_runtime::__private::Form for NetworkMessageEnvelopeParts {}

impl<'a> NetworkMessageEnvelopeForm for NetworkMessageParts<'a> {
}

impl<'a> NetworkMessageForm for NetworkMessageParts<'a> {
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessagePartsBody::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessagePartsBody::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessagePartsBody::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessagePartsBody::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessagePartsBody::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessagePartsBody::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessagePartsBody::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessagePartsBody::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        NetworkMessageWire::write_printed(self, w)
    }
}

impl NetworkMessageEnvelopeForm for NetworkMessageEnvelopeParts {
}

#[allow(dead_code)]
impl<'a> NetworkMessageParts<'a> {
    /// The parts of what `src` says, each accessor of [`NetworkMessageSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: NetworkMessageSource + ?Sized>(src: &'a S) -> Self {
        Self {
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        NetworkMessageWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl NetworkMessageEnvelopeParts {
    /// The parts of what `src` says, each accessor of [`NetworkMessageEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: NetworkMessageEnvelopeSource + ?Sized>(_src: &S) -> Self {
        Self {
        }
    }
}

#[allow(dead_code)]
impl<'a> NetworkMessageParts<'a> {
    /// The least value of `NetworkMessage`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        body: NetworkMessagePartsBody::CodecZenohOam(<super::oam::OamParts<'a>>::VACANT),
    };
}

impl<S: NetworkMessageWrite> ::sce_forge_runtime::__private::Form for NetworkMessageOwned<S> {}

impl<S: NetworkMessageWrite> NetworkMessageEnvelopeForm for NetworkMessageOwned<S> {
}

impl<S: NetworkMessageWrite> NetworkMessageForm for NetworkMessageOwned<S> {
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageOwnedVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        NetworkMessageWire::write_printed(self, w)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for NetworkMessageView<'a> {}

impl<'a> NetworkMessageEnvelopeForm for NetworkMessageView<'a> {
}

impl<'a> NetworkMessageForm for NetworkMessageView<'a> {
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", not(feature = "codec-response-final")))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", not(feature = "codec-response"), feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", not(feature = "codec-request"), feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", not(feature = "codec-push"), feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-declare"), feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-declare", feature = "codec-push", feature = "codec-request", feature = "codec-response", feature = "codec-response-final"))]
    fn body(&self) -> NetworkMessageVariantForm<'_, impl super::interest::InterestForm, impl super::response_final::ResponseFinalForm, impl super::response::ResponseForm, impl super::request::RequestForm, impl super::push::PushForm, impl super::declare::DeclareForm, impl super::oam::OamForm, impl super::oam::OamForm> {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => NetworkMessageVariantForm::CodecZenohInterest(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => NetworkMessageVariantForm::CodecZenohResponseFinal(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => NetworkMessageVariantForm::CodecZenohResponse(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => NetworkMessageVariantForm::CodecZenohRequest(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => NetworkMessageVariantForm::CodecZenohPush(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => NetworkMessageVariantForm::CodecZenohDeclare(_b),
            NetworkMessageViewVariant::CodecZenohOam(_b) => NetworkMessageVariantForm::CodecZenohOam(_b),
            NetworkMessageViewVariant::Default { tag, body } => NetworkMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        NetworkMessageWire::write_printed(self, w)
    }
}

/// The codec `NetworkMessage` itself: what writes a form of its value (its value,
/// its view or its parts, [`NetworkMessageParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetworkMessageWire;

#[allow(dead_code)]
impl NetworkMessageWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `NetworkMessage::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: NetworkMessageForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The tag of the arm `src` holds ([`NetworkMessageVariantForm::tag`]).
    pub fn tag_of<S: NetworkMessageForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: NetworkMessageForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        match src.body() {
            NetworkMessageVariantForm::CodecZenohInterest(_b) => super::interest::InterestForm::write_form(_b, w)?,
            #[cfg(feature = "codec-response-final")]
            NetworkMessageVariantForm::CodecZenohResponseFinal(_b) => super::response_final::ResponseFinalForm::write_form(_b, w)?,
            #[cfg(feature = "codec-response")]
            NetworkMessageVariantForm::CodecZenohResponse(_b) => super::response::ResponseForm::write_form(_b, w)?,
            #[cfg(feature = "codec-request")]
            NetworkMessageVariantForm::CodecZenohRequest(_b) => super::request::RequestForm::write_form(_b, w)?,
            #[cfg(feature = "codec-push")]
            NetworkMessageVariantForm::CodecZenohPush(_b) => super::push::PushForm::write_form(_b, w)?,
            #[cfg(feature = "codec-declare")]
            NetworkMessageVariantForm::CodecZenohDeclare(_b) => super::declare::DeclareForm::write_form(_b, w)?,
            NetworkMessageVariantForm::CodecZenohOam(_b) => super::oam::OamForm::write_form(_b, w)?,
            NetworkMessageVariantForm::Default { body: _b, .. } => super::oam::OamForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of<S: NetworkMessageForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        _n += match src.body() {
            NetworkMessageVariantForm::CodecZenohInterest(_b) => super::interest::InterestWire::size_of(_b),
            #[cfg(feature = "codec-response-final")]
            NetworkMessageVariantForm::CodecZenohResponseFinal(_b) => super::response_final::ResponseFinalWire::size_of(_b),
            #[cfg(feature = "codec-response")]
            NetworkMessageVariantForm::CodecZenohResponse(_b) => super::response::ResponseWire::size_of(_b),
            #[cfg(feature = "codec-request")]
            NetworkMessageVariantForm::CodecZenohRequest(_b) => super::request::RequestWire::size_of(_b),
            #[cfg(feature = "codec-push")]
            NetworkMessageVariantForm::CodecZenohPush(_b) => super::push::PushWire::size_of(_b),
            #[cfg(feature = "codec-declare")]
            NetworkMessageVariantForm::CodecZenohDeclare(_b) => super::declare::DeclareWire::size_of(_b),
            NetworkMessageVariantForm::CodecZenohOam(_b) => super::oam::OamWire::size_of(_b),
            NetworkMessageVariantForm::Default { body: _b, .. } => super::oam::OamWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `NetworkMessagePartsBody::CodecZenohInterest`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_interest<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::interest::InterestParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_interest(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_interest`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_interest<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::interest::InterestParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::interest::InterestForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_interest`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_interest(src: &NetworkMessageEnvelopeParts, body: &super::interest::InterestParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::interest::InterestWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `NetworkMessagePartsBody::CodecZenohResponseFinal`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-response-final")]
    pub fn encode_codec_zenoh_response_final<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::response_final::ResponseFinalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_response_final(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_response_final`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-response-final")]
    pub fn write_codec_zenoh_response_final<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::response_final::ResponseFinalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::response_final::ResponseFinalForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_response_final`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-response-final")]
    pub fn count_codec_zenoh_response_final(src: &NetworkMessageEnvelopeParts, body: &super::response_final::ResponseFinalParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::response_final::ResponseFinalWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `NetworkMessagePartsBody::CodecZenohResponse`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-response")]
    pub fn encode_codec_zenoh_response<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::response::ResponseParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_response(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_response`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-response")]
    pub fn write_codec_zenoh_response<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::response::ResponseParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::response::ResponseForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_response`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-response")]
    pub fn count_codec_zenoh_response(src: &NetworkMessageEnvelopeParts, body: &super::response::ResponseParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::response::ResponseWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `NetworkMessagePartsBody::CodecZenohRequest`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-request")]
    pub fn encode_codec_zenoh_request<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::request::RequestParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_request(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_request`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-request")]
    pub fn write_codec_zenoh_request<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::request::RequestParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::request::RequestForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_request`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-request")]
    pub fn count_codec_zenoh_request(src: &NetworkMessageEnvelopeParts, body: &super::request::RequestParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::request::RequestWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `NetworkMessagePartsBody::CodecZenohPush`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-push")]
    pub fn encode_codec_zenoh_push<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::push::PushParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_push(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_push`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-push")]
    pub fn write_codec_zenoh_push<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::push::PushParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::push::PushForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_push`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-push")]
    pub fn count_codec_zenoh_push(src: &NetworkMessageEnvelopeParts, body: &super::push::PushParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::push::PushWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `NetworkMessagePartsBody::CodecZenohDeclare`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-declare")]
    pub fn encode_codec_zenoh_declare<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::declare::DeclareParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_declare(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_declare`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-declare")]
    pub fn write_codec_zenoh_declare<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::declare::DeclareParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::declare::DeclareForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_declare`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-declare")]
    pub fn count_codec_zenoh_declare(src: &NetworkMessageEnvelopeParts, body: &super::declare::DeclareParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::declare::DeclareWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `NetworkMessagePartsBody::CodecZenohOam`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_oam<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::oam::OamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_oam(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_oam`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_oam<K: SceSink>(src: &NetworkMessageEnvelopeParts, body: &super::oam::OamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::oam::OamForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_oam`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_oam(src: &NetworkMessageEnvelopeParts, body: &super::oam::OamParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::oam::OamWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the default arm, whose tag is `tag`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<K: SceSink>(src: &NetworkMessageEnvelopeParts, tag: NetworkMessageUnknownTag, body: &super::oam::OamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, tag, body, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<K: SceSink>(src: &NetworkMessageEnvelopeParts, tag: NetworkMessageUnknownTag, body: &super::oam::OamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        let _ = tag;
        super::oam::OamForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_default(src: &NetworkMessageEnvelopeParts, tag: NetworkMessageUnknownTag, body: &super::oam::OamParts<'_>) -> usize {
        let _ = src;
        let _ = tag;
        let mut _n: usize = 0;
        _n += super::oam::OamWire::size_of(body);
        _n
    }
}

impl<S: NetworkMessageForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for NetworkMessageWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as NetworkMessageForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl NetworkMessageWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: NetworkMessageForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: NetworkMessageForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as NetworkMessageForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook0<'f>: super::response_final::ResponseFinalHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::response_final::ResponseFinalHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::response_final::ResponseFinalHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::response_final::ResponseFinalHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::response_final::ResponseFinalHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-response-final")]
impl<'f, H: ?Sized + super::response_final::ResponseFinalHook<'f>> NetworkMessageGatedHook0<'f> for H {}

#[cfg(not(feature = "codec-response-final"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook0<'f> {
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

#[cfg(not(feature = "codec-response-final"))]
impl<'f, H: ?Sized> NetworkMessageGatedHook0<'f> for H {}

#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook1<'f>: super::response::ResponseHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::response::ResponseHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::response::ResponseHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::response::ResponseHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::response::ResponseHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-response")]
impl<'f, H: ?Sized + super::response::ResponseHook<'f>> NetworkMessageGatedHook1<'f> for H {}

#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook1<'f> {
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

#[cfg(not(feature = "codec-response"))]
impl<'f, H: ?Sized> NetworkMessageGatedHook1<'f> for H {}

#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook2<'f>: super::request::RequestHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::request::RequestHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::request::RequestHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::request::RequestHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::request::RequestHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-request")]
impl<'f, H: ?Sized + super::request::RequestHook<'f>> NetworkMessageGatedHook2<'f> for H {}

#[cfg(not(feature = "codec-request"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook2<'f> {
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

#[cfg(not(feature = "codec-request"))]
impl<'f, H: ?Sized> NetworkMessageGatedHook2<'f> for H {}

#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook3<'f>: super::push::PushHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::push::PushHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::push::PushHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::push::PushHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::push::PushHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-push")]
impl<'f, H: ?Sized + super::push::PushHook<'f>> NetworkMessageGatedHook3<'f> for H {}

#[cfg(not(feature = "codec-push"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook3<'f> {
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

#[cfg(not(feature = "codec-push"))]
impl<'f, H: ?Sized> NetworkMessageGatedHook3<'f> for H {}

#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook4<'f>: super::declare::DeclareHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::declare::DeclareHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::declare::DeclareHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::declare::DeclareHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::declare::DeclareHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-declare")]
impl<'f, H: ?Sized + super::declare::DeclareHook<'f>> NetworkMessageGatedHook4<'f> for H {}

#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedHook4<'f> {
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

#[cfg(not(feature = "codec-declare"))]
impl<'f, H: ?Sized> NetworkMessageGatedHook4<'f> for H {}

/// What a read of `NetworkMessageView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait NetworkMessageHook<'f>: super::interest::InterestHook<'f> + NetworkMessageGatedHook0<'f> + NetworkMessageGatedHook1<'f> + NetworkMessageGatedHook2<'f> + NetworkMessageGatedHook3<'f> + NetworkMessageGatedHook4<'f> + super::oam::OamHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::interest::InterestHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as NetworkMessageGatedHook0<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as NetworkMessageGatedHook1<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as NetworkMessageGatedHook2<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as NetworkMessageGatedHook3<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as NetworkMessageGatedHook4<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::oam::OamHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::interest::InterestHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as NetworkMessageGatedHook0<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as NetworkMessageGatedHook1<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as NetworkMessageGatedHook2<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as NetworkMessageGatedHook3<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as NetworkMessageGatedHook4<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::oam::OamHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::interest::InterestHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as NetworkMessageGatedHook0<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as NetworkMessageGatedHook1<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as NetworkMessageGatedHook2<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as NetworkMessageGatedHook3<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as NetworkMessageGatedHook4<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::oam::OamHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::interest::InterestHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as NetworkMessageGatedHook0<'f>>::table_refused(self, entry, site, refused)
            || <Self as NetworkMessageGatedHook1<'f>>::table_refused(self, entry, site, refused)
            || <Self as NetworkMessageGatedHook2<'f>>::table_refused(self, entry, site, refused)
            || <Self as NetworkMessageGatedHook3<'f>>::table_refused(self, entry, site, refused)
            || <Self as NetworkMessageGatedHook4<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::oam::OamHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> NetworkMessageHook<'f> for H where H: super::interest::InterestHook<'f> + NetworkMessageGatedHook0<'f> + NetworkMessageGatedHook1<'f> + NetworkMessageGatedHook2<'f> + NetworkMessageGatedHook3<'f> + NetworkMessageGatedHook4<'f> + super::oam::OamHook<'f> {}

/// A `NetworkMessageHook` as the hook the table of `NetworkMessageView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct NetworkMessageTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + NetworkMessageHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for NetworkMessageTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as NetworkMessageHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as NetworkMessageHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as NetworkMessageHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as NetworkMessageHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `NetworkMessage` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct NetworkMessageWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for NetworkMessageWalk {
    type Entry<'b> = NetworkMessageView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        NetworkMessageView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: NetworkMessageHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for NetworkMessageWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        NetworkMessageView::read_with(_r, _h)
    }
}

/// The number each carrier of `NetworkMessage` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for NetworkMessageView<'a> {
    #[inline]
    fn carrier(&self, _field: u8) -> u64 {
        0
    }
}
// `NetworkMessageView` is what a decode of `NetworkMessage` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `NetworkMessage` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `NetworkMessage::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum NetworkMessageViewVariant<'a> {
    CodecZenohInterest(InterestView<'a>),
    #[cfg(feature = "codec-response-final")]
    CodecZenohResponseFinal(ResponseFinalView<'a>),
    #[cfg(feature = "codec-response")]
    CodecZenohResponse(ResponseView<'a>),
    #[cfg(feature = "codec-request")]
    CodecZenohRequest(RequestView<'a>),
    #[cfg(feature = "codec-push")]
    CodecZenohPush(PushView<'a>),
    #[cfg(feature = "codec-declare")]
    CodecZenohDeclare(DeclareView<'a>),
    CodecZenohOam(OamView<'a>),
    Default {
        tag: NetworkMessageUnknownTag,
        body: OamView<'a>,
    },
}

impl<'a> Default for NetworkMessageViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohOam(OamView::default())
    }
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct NetworkMessageView<'a> {
    pub body: NetworkMessageViewVariant<'a>,
}
#[allow(dead_code)]
impl<'a> NetworkMessageView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`NetworkMessageIn::decode`], held as a view. On success the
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
    pub fn read_with<H: NetworkMessageHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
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
    pub fn read_into_with<H: NetworkMessageHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
        // RFC §synth-5-B peek-byte / streaming-prefix:
        // streaming prefix decode (variable-length fields supported via
        // per-field present_if/tlv-chain/embed/repeat helpers). Peek-byte
        // mode additionally peeks the cursor's next byte for the variant
        // tag without advancing — the arm body decoder reads the peeked
        // byte as its own header byte (Zenoh response/request body MID
        // dispatch shape per network.c:347-364 + 220-235).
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
            25u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageViewVariant::CodecZenohInterest(_)) {
                    _out.body = NetworkMessageViewVariant::CodecZenohInterest(InterestView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::CodecZenohInterest(_b) = &mut _out.body {
                    InterestView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(feature = "codec-response-final")]
            26u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageViewVariant::CodecZenohResponseFinal(_)) {
                    _out.body = NetworkMessageViewVariant::CodecZenohResponseFinal(ResponseFinalView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::CodecZenohResponseFinal(_b) = &mut _out.body {
                    ResponseFinalView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-response-final"))]
            26u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-response")]
            27u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageViewVariant::CodecZenohResponse(_)) {
                    _out.body = NetworkMessageViewVariant::CodecZenohResponse(ResponseView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::CodecZenohResponse(_b) = &mut _out.body {
                    ResponseView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-response"))]
            27u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-request")]
            28u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageViewVariant::CodecZenohRequest(_)) {
                    _out.body = NetworkMessageViewVariant::CodecZenohRequest(RequestView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::CodecZenohRequest(_b) = &mut _out.body {
                    RequestView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-request"))]
            28u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-push")]
            29u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageViewVariant::CodecZenohPush(_)) {
                    _out.body = NetworkMessageViewVariant::CodecZenohPush(PushView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::CodecZenohPush(_b) = &mut _out.body {
                    PushView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-push"))]
            29u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-declare")]
            30u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageViewVariant::CodecZenohDeclare(_)) {
                    _out.body = NetworkMessageViewVariant::CodecZenohDeclare(DeclareView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::CodecZenohDeclare(_b) = &mut _out.body {
                    DeclareView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-declare"))]
            30u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            31u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, NetworkMessageViewVariant::CodecZenohOam(_)) {
                    _out.body = NetworkMessageViewVariant::CodecZenohOam(OamView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::CodecZenohOam(_b) = &mut _out.body {
                    OamView::read_into_with(cursor, _b, _hook);
                }
            }
            other => {
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::Default { tag: _t, .. } = &mut _out.body {
                    *_t = NetworkMessageUnknownTag(other);
                } else {
                    _out.body = NetworkMessageViewVariant::Default {
                        tag: NetworkMessageUnknownTag(other),
                        body: OamView::default(),
                    };
                }
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageViewVariant::Default { body: _b, .. } = &mut _out.body {
                    OamView::read_into_with(cursor, _b, _hook);
                }
            }
        }

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: NetworkMessageHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`NetworkMessageIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut NetworkMessageIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: NetworkMessageLentStorage {
        match &self.body {
            NetworkMessageViewVariant::CodecZenohInterest(_b) => {
                _out.body = NetworkMessageVariantIn::CodecZenohInterest(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohInterest(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-response-final")]
            NetworkMessageViewVariant::CodecZenohResponseFinal(_b) => {
                _out.body = NetworkMessageVariantIn::CodecZenohResponseFinal(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohResponseFinal(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-response")]
            NetworkMessageViewVariant::CodecZenohResponse(_b) => {
                _out.body = NetworkMessageVariantIn::CodecZenohResponse(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohResponse(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-request")]
            NetworkMessageViewVariant::CodecZenohRequest(_b) => {
                _out.body = NetworkMessageVariantIn::CodecZenohRequest(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohRequest(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-push")]
            NetworkMessageViewVariant::CodecZenohPush(_b) => {
                _out.body = NetworkMessageVariantIn::CodecZenohPush(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohPush(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-declare")]
            NetworkMessageViewVariant::CodecZenohDeclare(_b) => {
                _out.body = NetworkMessageVariantIn::CodecZenohDeclare(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohDeclare(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            NetworkMessageViewVariant::CodecZenohOam(_b) => {
                _out.body = NetworkMessageVariantIn::CodecZenohOam(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohOam(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            NetworkMessageViewVariant::Default { tag, body } => {
                _out.body = NetworkMessageVariantIn::Default {
                    tag: *tag,
                    body: Default::default(),
                };
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::Default { body: _o, .. } = &mut _out.body {
                    body.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`NetworkMessageIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        NetworkMessageWire::encode_form(self, w)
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

// ── Records (ADR 0130) ───────────────────────────────────────────────
// The frames of `NetworkMessage` laid one after the other, read one record
// at a time: `next` peeks the tag of a record and hands out a handle of the arm
// it names, and the arm's view is read only when the handle is, so the stack
// under the call that reads it holds that arm's view and no other. A record
// handed out and not read is skipped as the arm it was handed out as, never as
// the view of every arm.

/// How a record of the arm `CodecZenohInterest` is read: as
/// [`InterestView`], from where the record starts.
#[allow(dead_code)]
pub struct NetworkMessageCodecZenohInterestRecord;

impl ::sce_forge_runtime::codec::RecordRead for NetworkMessageCodecZenohInterestRecord {
    type View<'f> = InterestView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        InterestView::read_with(reader, &mut ())
    }
}

impl<'f, H: super::interest::InterestHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for NetworkMessageCodecZenohInterestRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        InterestView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohResponseFinal` is read: as
/// [`ResponseFinalView`], from where the record starts.
#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub struct NetworkMessageCodecZenohResponseFinalRecord;

#[cfg(feature = "codec-response-final")]
impl ::sce_forge_runtime::codec::RecordRead for NetworkMessageCodecZenohResponseFinalRecord {
    type View<'f> = ResponseFinalView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        ResponseFinalView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-response-final")]
impl<'f, H: super::response_final::ResponseFinalHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for NetworkMessageCodecZenohResponseFinalRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        ResponseFinalView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohResponse` is read: as
/// [`ResponseView`], from where the record starts.
#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub struct NetworkMessageCodecZenohResponseRecord;

#[cfg(feature = "codec-response")]
impl ::sce_forge_runtime::codec::RecordRead for NetworkMessageCodecZenohResponseRecord {
    type View<'f> = ResponseView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        ResponseView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-response")]
impl<'f, H: super::response::ResponseHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for NetworkMessageCodecZenohResponseRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        ResponseView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohRequest` is read: as
/// [`RequestView`], from where the record starts.
#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub struct NetworkMessageCodecZenohRequestRecord;

#[cfg(feature = "codec-request")]
impl ::sce_forge_runtime::codec::RecordRead for NetworkMessageCodecZenohRequestRecord {
    type View<'f> = RequestView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        RequestView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-request")]
impl<'f, H: super::request::RequestHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for NetworkMessageCodecZenohRequestRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        RequestView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohPush` is read: as
/// [`PushView`], from where the record starts.
#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub struct NetworkMessageCodecZenohPushRecord;

#[cfg(feature = "codec-push")]
impl ::sce_forge_runtime::codec::RecordRead for NetworkMessageCodecZenohPushRecord {
    type View<'f> = PushView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        PushView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-push")]
impl<'f, H: super::push::PushHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for NetworkMessageCodecZenohPushRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        PushView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohDeclare` is read: as
/// [`DeclareView`], from where the record starts.
#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub struct NetworkMessageCodecZenohDeclareRecord;

#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::RecordRead for NetworkMessageCodecZenohDeclareRecord {
    type View<'f> = DeclareView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        DeclareView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-declare")]
impl<'f, H: super::declare::DeclareHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for NetworkMessageCodecZenohDeclareRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        DeclareView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohOam` is read: as
/// [`OamView`], from where the record starts.
#[allow(dead_code)]
pub struct NetworkMessageCodecZenohOamRecord;

impl ::sce_forge_runtime::codec::RecordRead for NetworkMessageCodecZenohOamRecord {
    type View<'f> = OamView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        OamView::read_with(reader, &mut ())
    }
}

impl<'f, H: super::oam::OamHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for NetworkMessageCodecZenohOamRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        OamView::read_with(reader, hook)
    }
}

/// One record of a [`NetworkMessageRecords`], of the arm its tag names, not
/// yet read: a borrow of the reader and nothing else. `read()` reads the arm's
/// view and `read_with(hook)` shows `hook` each chain entry as it is read; a
/// record not read is skipped by the next `next`, as its own arm.
// Each arm is named by the codec the document names for it, the name the
// view's variant gives the same arm, so a consumer matches both by one name.
// With no default arm here, those names can share a prefix the generator did
// not choose and may not strip.
#[allow(dead_code, clippy::enum_variant_names)]
pub enum NetworkMessageRecord<'r, 'f> {
    CodecZenohInterest(::sce_forge_runtime::codec::Record<'r, 'f, NetworkMessageCodecZenohInterestRecord>),
    #[cfg(feature = "codec-response-final")]
    CodecZenohResponseFinal(::sce_forge_runtime::codec::Record<'r, 'f, NetworkMessageCodecZenohResponseFinalRecord>),
    #[cfg(feature = "codec-response")]
    CodecZenohResponse(::sce_forge_runtime::codec::Record<'r, 'f, NetworkMessageCodecZenohResponseRecord>),
    #[cfg(feature = "codec-request")]
    CodecZenohRequest(::sce_forge_runtime::codec::Record<'r, 'f, NetworkMessageCodecZenohRequestRecord>),
    #[cfg(feature = "codec-push")]
    CodecZenohPush(::sce_forge_runtime::codec::Record<'r, 'f, NetworkMessageCodecZenohPushRecord>),
    #[cfg(feature = "codec-declare")]
    CodecZenohDeclare(::sce_forge_runtime::codec::Record<'r, 'f, NetworkMessageCodecZenohDeclareRecord>),
    CodecZenohOam(::sce_forge_runtime::codec::Record<'r, 'f, NetworkMessageCodecZenohOamRecord>),
}

// A record is a handle and its arm, whatever the arms' views hold, so handing
// one out costs the consumer two words of stack on every target.
const _: () = assert!(core::mem::size_of::<NetworkMessageRecord<'static, 'static>>() <= 64);

/// The frames of `NetworkMessage` laid one after the other in `&'f [u8]`,
/// read one record at a time through one reader (docs/adr/0130). The sequence
/// ends at the end of the bytes, at a tag no arm names (the start of something
/// else, which a single frame's default arm would take), and at the first
/// refusal, which is its verdict.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct NetworkMessageRecords<'f>(::sce_forge_runtime::codec::Records<'f>);

#[allow(dead_code)]
impl<'f> NetworkMessageRecords<'f> {
    /// The records of `bytes`, none read.
    pub const fn new(bytes: &'f [u8]) -> Self {
        Self(::sce_forge_runtime::codec::Records::new(bytes))
    }

    /// The bytes of the records read whole: where a refused record, or the
    /// first byte no arm's tag names, begins.
    pub const fn consumed(&self) -> usize {
        self.0.consumed()
    }

    /// The sequence's verdict: the first refusal of any record read, or `Ok`.
    pub fn verdict(&self) -> Result<(), CodecError> {
        self.0.verdict()
    }

    /// The next record, of the arm its tag names; `None` at the end of the
    /// bytes, at a tag no arm names and once a record was refused.
    // A record borrows the sequence it was read from, which `Iterator::next`
    // cannot say: the consumer reads one record and then asks for the next.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<NetworkMessageRecord<'_, 'f>> {
        let _peek = self.0.head()?;
        match _peek & 0x1F {
            25u8 => Some(NetworkMessageRecord::CodecZenohInterest(self.0.record())),
            #[cfg(feature = "codec-response-final")]
            26u8 => Some(NetworkMessageRecord::CodecZenohResponseFinal(self.0.record())),
            #[cfg(not(feature = "codec-response-final"))]
            26u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-response")]
            27u8 => Some(NetworkMessageRecord::CodecZenohResponse(self.0.record())),
            #[cfg(not(feature = "codec-response"))]
            27u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-request")]
            28u8 => Some(NetworkMessageRecord::CodecZenohRequest(self.0.record())),
            #[cfg(not(feature = "codec-request"))]
            28u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-push")]
            29u8 => Some(NetworkMessageRecord::CodecZenohPush(self.0.record())),
            #[cfg(not(feature = "codec-push"))]
            29u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-declare")]
            30u8 => Some(NetworkMessageRecord::CodecZenohDeclare(self.0.record())),
            #[cfg(not(feature = "codec-declare"))]
            30u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            31u8 => Some(NetworkMessageRecord::CodecZenohOam(self.0.record())),
            _ => None,
        }
    }
}

// ── Dispatch (ADR 0202) ──────────────────────────────────────────────
// A frame of `NetworkMessage` read as the arm its tag names: that arm's view
// is read from where the frame starts and handed to the arm's method, so the
// stack under the read holds that arm's view and no other.

/// What a read of a frame of `NetworkMessage` hands the arm its tag names to
/// (docs/adr/0202): one method per arm, handed the arm's view, read whole, and
/// the hook each chain entry of it was shown to. What the method answers is
/// what [`NetworkMessageView::dispatch_with`] answers.
#[allow(dead_code)]
pub trait NetworkMessageVisitor<'f, H = ()> {
    /// What each method answers.
    type Out;

    /// The frame is the arm `CodecZenohInterest`: its view, read whole.
    fn visit_codec_zenoh_interest(&mut self, view: InterestView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohResponseFinal`: its view, read whole.
    #[cfg(feature = "codec-response-final")]
    fn visit_codec_zenoh_response_final(&mut self, view: ResponseFinalView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohResponse`: its view, read whole.
    #[cfg(feature = "codec-response")]
    fn visit_codec_zenoh_response(&mut self, view: ResponseView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohRequest`: its view, read whole.
    #[cfg(feature = "codec-request")]
    fn visit_codec_zenoh_request(&mut self, view: RequestView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohPush`: its view, read whole.
    #[cfg(feature = "codec-push")]
    fn visit_codec_zenoh_push(&mut self, view: PushView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohDeclare`: its view, read whole.
    #[cfg(feature = "codec-declare")]
    fn visit_codec_zenoh_declare(&mut self, view: DeclareView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohOam`: its view, read whole.
    fn visit_codec_zenoh_oam(&mut self, view: OamView<'f>, hook: &mut H) -> Self::Out;

    /// The frame's tag, `tag`, is one no arm names: the view of the catch-all,
    /// read whole.
    fn other(&mut self, tag: NetworkMessageUnknownTag, view: OamView<'f>, hook: &mut H) -> Self::Out;

    /// The frame's tag names an arm this build leaves out (docs/adr/0072), and
    /// `head` is its first byte: nothing of the frame is read, and the cursor
    /// stays where it starts. Refused with `VariantArmNotBuilt`, as the decode
    /// refuses it, unless the implementation answers for it.
    fn unbuilt(&mut self, head: u8) -> Result<Self::Out, CodecError> {
        let _ = head;
        Err(CodecError::VariantArmNotBuilt)
    }
}

#[allow(dead_code)]
impl<'a> NetworkMessageView<'a> {
    /// Read the frame at `cursor` as the arm its tag names and hand that arm's
    /// view to the arm's method of `visitor` (docs/adr/0202), every chain entry
    /// admitted: [`Self::dispatch_with`] with `()` as the hook.
    pub fn dispatch<'f, V: NetworkMessageVisitor<'f>>(cursor: &mut SceCursor<'f>, visitor: &mut V) -> Result<V::Out, CodecError> {
        Self::dispatch_with(cursor, &mut (), visitor)
    }

    /// Read the frame at `cursor` as the arm its tag names, each chain entry
    /// shown to `hook` as it is read, and hand that arm's view and `hook` to
    /// the arm's method of `visitor` (docs/adr/0202): its answer is the answer.
    /// The cursor moves past the frame where the arm's view was read whole,
    /// as a decode moves it; a frame the arm's read refuses is answered with
    /// its refusal, no method is handed it, and the cursor stays where the
    /// frame starts.
    pub fn dispatch_with<'f, H: NetworkMessageHook<'f>, V: NetworkMessageVisitor<'f, H>>(cursor: &mut SceCursor<'f>, hook: &mut H, visitor: &mut V) -> Result<V::Out, CodecError> {
        let _peek = cursor.peek_u8()?;
        match _peek & 0x1F {
            25u8 => {
                let view = cursor.read_frame(|reader| InterestView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_interest(view, hook))
            }
            #[cfg(feature = "codec-response-final")]
            26u8 => {
                let view = cursor.read_frame(|reader| ResponseFinalView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_response_final(view, hook))
            }
            #[cfg(not(feature = "codec-response-final"))]
            26u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-response")]
            27u8 => {
                let view = cursor.read_frame(|reader| ResponseView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_response(view, hook))
            }
            #[cfg(not(feature = "codec-response"))]
            27u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-request")]
            28u8 => {
                let view = cursor.read_frame(|reader| RequestView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_request(view, hook))
            }
            #[cfg(not(feature = "codec-request"))]
            28u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-push")]
            29u8 => {
                let view = cursor.read_frame(|reader| PushView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_push(view, hook))
            }
            #[cfg(not(feature = "codec-push"))]
            29u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-declare")]
            30u8 => {
                let view = cursor.read_frame(|reader| DeclareView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_declare(view, hook))
            }
            #[cfg(not(feature = "codec-declare"))]
            30u8 => visitor.unbuilt(_peek),
            31u8 => {
                let view = cursor.read_frame(|reader| OamView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_oam(view, hook))
            }
            other => {
                let view = cursor.read_frame(|reader| OamView::read_with(reader, hook))?;
                Ok(visitor.other(NetworkMessageUnknownTag(other), view, hook))
            }
        }
    }
}

// ── Owned projection (storage-parameterised native form) ─────────────
// `NetworkMessage<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `NetworkMessageOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `NetworkMessageOwned<Heap>` holds growable
// containers with the declared capacities advisory, `NetworkMessageOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `NetworkMessageOwned` alone is the build's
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
// `let v: NetworkMessageOwned = NetworkMessageOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> NetworkMessageVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: NetworkMessageLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: NetworkMessageFrom<'a>>(self) -> Result<NetworkMessageOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohInterest(_b) => NetworkMessageOwnedVariant::CodecZenohInterest(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_b) => NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_b) => NetworkMessageOwnedVariant::CodecZenohResponse(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_b) => NetworkMessageOwnedVariant::CodecZenohRequest(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_b) => NetworkMessageOwnedVariant::CodecZenohPush(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_b) => NetworkMessageOwnedVariant::CodecZenohDeclare(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohOam(_b) => NetworkMessageOwnedVariant::CodecZenohOam(_b.try_into_owned_in::<S>()?),
            Self::Default { tag, body } => NetworkMessageOwnedVariant::Default { tag, body: body.try_into_owned_in::<S>()? },
        })
    }
}

#[allow(dead_code)]
impl<S: NetworkMessageStorage> NetworkMessageOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn try_as_borrowed(&self) -> Result<NetworkMessageVariantIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut NetworkMessageVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        match self {
            NetworkMessageOwnedVariant::CodecZenohInterest(_b) => {
                *_out = NetworkMessageVariantIn::CodecZenohInterest(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohInterest(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-response-final")]
            NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b) => {
                *_out = NetworkMessageVariantIn::CodecZenohResponseFinal(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohResponseFinal(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-response")]
            NetworkMessageOwnedVariant::CodecZenohResponse(_b) => {
                *_out = NetworkMessageVariantIn::CodecZenohResponse(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohResponse(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-request")]
            NetworkMessageOwnedVariant::CodecZenohRequest(_b) => {
                *_out = NetworkMessageVariantIn::CodecZenohRequest(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohRequest(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-push")]
            NetworkMessageOwnedVariant::CodecZenohPush(_b) => {
                *_out = NetworkMessageVariantIn::CodecZenohPush(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohPush(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-declare")]
            NetworkMessageOwnedVariant::CodecZenohDeclare(_b) => {
                *_out = NetworkMessageVariantIn::CodecZenohDeclare(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohDeclare(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            NetworkMessageOwnedVariant::CodecZenohOam(_b) => {
                *_out = NetworkMessageVariantIn::CodecZenohOam(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::CodecZenohOam(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            NetworkMessageOwnedVariant::Default { tag, body } => {
                *_out = NetworkMessageVariantIn::Default { tag: *tag, body: Default::default() };
                #[allow(irrefutable_let_patterns)]
                if let NetworkMessageVariantIn::Default { body: _o, .. } = _out {
                    body.try_as_borrowed_into(_o)?;
                }
            }
        }
        Ok(())
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `NetworkMessage<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> NetworkMessageIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: NetworkMessageLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`NetworkMessageOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: NetworkMessageFrom<'a>>(self) -> Result<NetworkMessageOwned<S>, CodecError> {
        Ok(NetworkMessageOwned {
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: NetworkMessageStorage> NetworkMessageOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<NetworkMessageIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut NetworkMessageIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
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
    pub fn transcode_in<D: for<'x> NetworkMessageFrom<'x>>(&self) -> Result<NetworkMessageOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

#[cfg(feature = "codec-response-final")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Origin: super::response_final::ResponseFinalOrigin {}

#[cfg(feature = "codec-response-final")]
impl<S: super::response_final::ResponseFinalOrigin> NetworkMessageGatedChild1Origin for S {}

#[cfg(not(feature = "codec-response-final"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild1Origin {}

#[cfg(not(feature = "codec-response-final"))]
impl<S> NetworkMessageGatedChild1Origin for S {}

#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Origin: super::response::ResponseOrigin {}

#[cfg(feature = "codec-response")]
impl<S: super::response::ResponseOrigin> NetworkMessageGatedChild2Origin for S {}

#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild2Origin {}

#[cfg(not(feature = "codec-response"))]
impl<S> NetworkMessageGatedChild2Origin for S {}

#[cfg(feature = "codec-request")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Origin: super::request::RequestOrigin {}

#[cfg(feature = "codec-request")]
impl<S: super::request::RequestOrigin> NetworkMessageGatedChild3Origin for S {}

#[cfg(not(feature = "codec-request"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild3Origin {}

#[cfg(not(feature = "codec-request"))]
impl<S> NetworkMessageGatedChild3Origin for S {}

#[cfg(feature = "codec-push")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Origin: super::push::PushOrigin {}

#[cfg(feature = "codec-push")]
impl<S: super::push::PushOrigin> NetworkMessageGatedChild4Origin for S {}

#[cfg(not(feature = "codec-push"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild4Origin {}

#[cfg(not(feature = "codec-push"))]
impl<S> NetworkMessageGatedChild4Origin for S {}

#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Origin: super::declare::DeclareOrigin {}

#[cfg(feature = "codec-declare")]
impl<S: super::declare::DeclareOrigin> NetworkMessageGatedChild5Origin for S {}

#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait NetworkMessageGatedChild5Origin {}

#[cfg(not(feature = "codec-declare"))]
impl<S> NetworkMessageGatedChild5Origin for S {}

/// What the origin projection of `NetworkMessage` asks of a storage profile
/// beside NetworkMessageStorage: that it is an origin profile, and
/// that each byte string and text of `NetworkMessage` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait NetworkMessageOrigin: NetworkMessageStorage + ::sce_forge_runtime::codec::OriginStorage + super::interest::InterestOrigin + NetworkMessageGatedChild1Origin + NetworkMessageGatedChild2Origin + NetworkMessageGatedChild3Origin + NetworkMessageGatedChild4Origin + NetworkMessageGatedChild5Origin + super::oam::OamOrigin {}

impl<S: NetworkMessageStorage + ::sce_forge_runtime::codec::OriginStorage + super::interest::InterestOrigin + NetworkMessageGatedChild1Origin + NetworkMessageGatedChild2Origin + NetworkMessageGatedChild3Origin + NetworkMessageGatedChild4Origin + NetworkMessageGatedChild5Origin + super::oam::OamOrigin> NetworkMessageOrigin for S {}

#[allow(dead_code)]
impl<'a, D> NetworkMessageVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: NetworkMessageLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: NetworkMessageOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<NetworkMessageOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohInterest(_b) => NetworkMessageOwnedVariant::CodecZenohInterest(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-response-final")]
            Self::CodecZenohResponseFinal(_b) => NetworkMessageOwnedVariant::CodecZenohResponseFinal(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-response")]
            Self::CodecZenohResponse(_b) => NetworkMessageOwnedVariant::CodecZenohResponse(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-request")]
            Self::CodecZenohRequest(_b) => NetworkMessageOwnedVariant::CodecZenohRequest(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-push")]
            Self::CodecZenohPush(_b) => NetworkMessageOwnedVariant::CodecZenohPush(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-declare")]
            Self::CodecZenohDeclare(_b) => NetworkMessageOwnedVariant::CodecZenohDeclare(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohOam(_b) => NetworkMessageOwnedVariant::CodecZenohOam(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default { tag, body } => NetworkMessageOwnedVariant::Default { tag, body: body.try_into_owned_in_origin::<S>(origin)? },
        })
    }
}

#[allow(dead_code)]
impl<'a, D> NetworkMessageIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: NetworkMessageLentStorage {
    /// Project this borrowed view into an owned [`NetworkMessageOwned`]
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
    pub fn try_into_owned_in_origin<S: NetworkMessageOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<NetworkMessageOwned<S>, CodecError> {
        Ok(NetworkMessageOwned {
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}