// SCE-MAP: transport_message:27 :: _forge_body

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

use super::transport_oam::TransportOamView;
#[cfg(feature = "codec-init-body")]
use super::transport_init::TransportInitView;
#[cfg(feature = "codec-open-body")]
use super::transport_open::TransportOpenView;
#[cfg(feature = "codec-close")]
use super::transport_close::TransportCloseView;
#[cfg(feature = "codec-keep-alive")]
use super::transport_keep_alive::TransportKeepAliveView;
use super::transport_frame_header::TransportFrameHeaderView;
#[cfg(feature = "codec-fragment")]
use super::transport_fragment_header::TransportFragmentHeaderView;
#[cfg(feature = "codec-join")]
use super::transport_join::TransportJoinView;

/// A tag `TransportMessage` names no arm for, which its default arm holds: a
/// value inside the 5 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct TransportMessageUnknownTag(u8);

#[allow(dead_code)]
impl TransportMessageUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits or
    /// is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            0..=7 => None,
            _ if tag > 31 => None,
            _ => Some(Self(tag)),
        }
    }

    /// The tag.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl ::sce_forge_runtime::codec::UnknownTag for TransportMessageUnknownTag {
    const SPACE: ::sce_forge_runtime::codec::TagSpace =
        ::sce_forge_runtime::codec::TagSpace::new(31, &[(0, 7)]);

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
use super::transport_oam::TransportOamOwned;
#[cfg(feature = "codec-init-body")]
use super::transport_init::TransportInitOwned;
#[cfg(feature = "codec-open-body")]
use super::transport_open::TransportOpenOwned;
#[cfg(feature = "codec-close")]
use super::transport_close::TransportCloseOwned;
#[cfg(feature = "codec-keep-alive")]
use super::transport_keep_alive::TransportKeepAliveOwned;
use super::transport_frame_header::TransportFrameHeaderOwned;
#[cfg(feature = "codec-fragment")]
use super::transport_fragment_header::TransportFragmentHeaderOwned;
#[cfg(feature = "codec-join")]
use super::transport_join::TransportJoinOwned;
#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1: super::transport_init::TransportInitStorage {}

#[cfg(feature = "codec-init-body")]
impl<S: super::transport_init::TransportInitStorage> TransportMessageGatedChild1 for S {}

#[cfg(not(feature = "codec-init-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1 {}

#[cfg(not(feature = "codec-init-body"))]
impl<S> TransportMessageGatedChild1 for S {}

#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Lent: super::transport_init::TransportInitLentStorage {}

#[cfg(feature = "codec-init-body")]
impl<S: super::transport_init::TransportInitLentStorage> TransportMessageGatedChild1Lent for S {}

#[cfg(not(feature = "codec-init-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Lent {}

#[cfg(not(feature = "codec-init-body"))]
impl<S> TransportMessageGatedChild1Lent for S {}

#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1From<'f>: super::transport_init::TransportInitFrom<'f> {}

#[cfg(feature = "codec-init-body")]
impl<'f, S: super::transport_init::TransportInitFrom<'f>> TransportMessageGatedChild1From<'f> for S {}

#[cfg(not(feature = "codec-init-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1From<'f> {}

#[cfg(not(feature = "codec-init-body"))]
impl<S> TransportMessageGatedChild1From<'_> for S {}

#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Stated: super::transport_init::TransportInitStated {}

#[cfg(feature = "codec-init-body")]
impl<S: super::transport_init::TransportInitStated> TransportMessageGatedChild1Stated for S {}

#[cfg(not(feature = "codec-init-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Stated {}

#[cfg(not(feature = "codec-init-body"))]
impl<S> TransportMessageGatedChild1Stated for S {}

#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Write: super::transport_init::TransportInitWrite {}

#[cfg(feature = "codec-init-body")]
impl<S: super::transport_init::TransportInitWrite> TransportMessageGatedChild1Write for S {}

#[cfg(not(feature = "codec-init-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Write {}

#[cfg(not(feature = "codec-init-body"))]
impl<S> TransportMessageGatedChild1Write for S {}

#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2: super::transport_open::TransportOpenStorage {}

#[cfg(feature = "codec-open-body")]
impl<S: super::transport_open::TransportOpenStorage> TransportMessageGatedChild2 for S {}

#[cfg(not(feature = "codec-open-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2 {}

#[cfg(not(feature = "codec-open-body"))]
impl<S> TransportMessageGatedChild2 for S {}

#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Lent: super::transport_open::TransportOpenLentStorage {}

#[cfg(feature = "codec-open-body")]
impl<S: super::transport_open::TransportOpenLentStorage> TransportMessageGatedChild2Lent for S {}

#[cfg(not(feature = "codec-open-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Lent {}

#[cfg(not(feature = "codec-open-body"))]
impl<S> TransportMessageGatedChild2Lent for S {}

#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2From<'f>: super::transport_open::TransportOpenFrom<'f> {}

#[cfg(feature = "codec-open-body")]
impl<'f, S: super::transport_open::TransportOpenFrom<'f>> TransportMessageGatedChild2From<'f> for S {}

#[cfg(not(feature = "codec-open-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2From<'f> {}

#[cfg(not(feature = "codec-open-body"))]
impl<S> TransportMessageGatedChild2From<'_> for S {}

#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Stated: super::transport_open::TransportOpenStated {}

#[cfg(feature = "codec-open-body")]
impl<S: super::transport_open::TransportOpenStated> TransportMessageGatedChild2Stated for S {}

#[cfg(not(feature = "codec-open-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Stated {}

#[cfg(not(feature = "codec-open-body"))]
impl<S> TransportMessageGatedChild2Stated for S {}

#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Write: super::transport_open::TransportOpenWrite {}

#[cfg(feature = "codec-open-body")]
impl<S: super::transport_open::TransportOpenWrite> TransportMessageGatedChild2Write for S {}

#[cfg(not(feature = "codec-open-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Write {}

#[cfg(not(feature = "codec-open-body"))]
impl<S> TransportMessageGatedChild2Write for S {}

#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3: super::transport_close::TransportCloseStorage {}

#[cfg(feature = "codec-close")]
impl<S: super::transport_close::TransportCloseStorage> TransportMessageGatedChild3 for S {}

#[cfg(not(feature = "codec-close"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3 {}

#[cfg(not(feature = "codec-close"))]
impl<S> TransportMessageGatedChild3 for S {}

#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Lent: super::transport_close::TransportCloseLentStorage {}

#[cfg(feature = "codec-close")]
impl<S: super::transport_close::TransportCloseLentStorage> TransportMessageGatedChild3Lent for S {}

#[cfg(not(feature = "codec-close"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Lent {}

#[cfg(not(feature = "codec-close"))]
impl<S> TransportMessageGatedChild3Lent for S {}

#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3From<'f>: super::transport_close::TransportCloseFrom<'f> {}

#[cfg(feature = "codec-close")]
impl<'f, S: super::transport_close::TransportCloseFrom<'f>> TransportMessageGatedChild3From<'f> for S {}

#[cfg(not(feature = "codec-close"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3From<'f> {}

#[cfg(not(feature = "codec-close"))]
impl<S> TransportMessageGatedChild3From<'_> for S {}

#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Stated: super::transport_close::TransportCloseStated {}

#[cfg(feature = "codec-close")]
impl<S: super::transport_close::TransportCloseStated> TransportMessageGatedChild3Stated for S {}

#[cfg(not(feature = "codec-close"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Stated {}

#[cfg(not(feature = "codec-close"))]
impl<S> TransportMessageGatedChild3Stated for S {}

#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Write: super::transport_close::TransportCloseWrite {}

#[cfg(feature = "codec-close")]
impl<S: super::transport_close::TransportCloseWrite> TransportMessageGatedChild3Write for S {}

#[cfg(not(feature = "codec-close"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Write {}

#[cfg(not(feature = "codec-close"))]
impl<S> TransportMessageGatedChild3Write for S {}

#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4: super::transport_keep_alive::TransportKeepAliveStorage {}

#[cfg(feature = "codec-keep-alive")]
impl<S: super::transport_keep_alive::TransportKeepAliveStorage> TransportMessageGatedChild4 for S {}

#[cfg(not(feature = "codec-keep-alive"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4 {}

#[cfg(not(feature = "codec-keep-alive"))]
impl<S> TransportMessageGatedChild4 for S {}

#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Lent: super::transport_keep_alive::TransportKeepAliveLentStorage {}

#[cfg(feature = "codec-keep-alive")]
impl<S: super::transport_keep_alive::TransportKeepAliveLentStorage> TransportMessageGatedChild4Lent for S {}

#[cfg(not(feature = "codec-keep-alive"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Lent {}

#[cfg(not(feature = "codec-keep-alive"))]
impl<S> TransportMessageGatedChild4Lent for S {}

#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4From<'f>: super::transport_keep_alive::TransportKeepAliveFrom<'f> {}

#[cfg(feature = "codec-keep-alive")]
impl<'f, S: super::transport_keep_alive::TransportKeepAliveFrom<'f>> TransportMessageGatedChild4From<'f> for S {}

#[cfg(not(feature = "codec-keep-alive"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4From<'f> {}

#[cfg(not(feature = "codec-keep-alive"))]
impl<S> TransportMessageGatedChild4From<'_> for S {}

#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Stated: super::transport_keep_alive::TransportKeepAliveStated {}

#[cfg(feature = "codec-keep-alive")]
impl<S: super::transport_keep_alive::TransportKeepAliveStated> TransportMessageGatedChild4Stated for S {}

#[cfg(not(feature = "codec-keep-alive"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Stated {}

#[cfg(not(feature = "codec-keep-alive"))]
impl<S> TransportMessageGatedChild4Stated for S {}

#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Write: super::transport_keep_alive::TransportKeepAliveWrite {}

#[cfg(feature = "codec-keep-alive")]
impl<S: super::transport_keep_alive::TransportKeepAliveWrite> TransportMessageGatedChild4Write for S {}

#[cfg(not(feature = "codec-keep-alive"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Write {}

#[cfg(not(feature = "codec-keep-alive"))]
impl<S> TransportMessageGatedChild4Write for S {}

#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6: super::transport_fragment_header::TransportFragmentHeaderStorage {}

#[cfg(feature = "codec-fragment")]
impl<S: super::transport_fragment_header::TransportFragmentHeaderStorage> TransportMessageGatedChild6 for S {}

#[cfg(not(feature = "codec-fragment"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6 {}

#[cfg(not(feature = "codec-fragment"))]
impl<S> TransportMessageGatedChild6 for S {}

#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Lent: super::transport_fragment_header::TransportFragmentHeaderLentStorage {}

#[cfg(feature = "codec-fragment")]
impl<S: super::transport_fragment_header::TransportFragmentHeaderLentStorage> TransportMessageGatedChild6Lent for S {}

#[cfg(not(feature = "codec-fragment"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Lent {}

#[cfg(not(feature = "codec-fragment"))]
impl<S> TransportMessageGatedChild6Lent for S {}

#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6From<'f>: super::transport_fragment_header::TransportFragmentHeaderFrom<'f> {}

#[cfg(feature = "codec-fragment")]
impl<'f, S: super::transport_fragment_header::TransportFragmentHeaderFrom<'f>> TransportMessageGatedChild6From<'f> for S {}

#[cfg(not(feature = "codec-fragment"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6From<'f> {}

#[cfg(not(feature = "codec-fragment"))]
impl<S> TransportMessageGatedChild6From<'_> for S {}

#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Stated: super::transport_fragment_header::TransportFragmentHeaderStated {}

#[cfg(feature = "codec-fragment")]
impl<S: super::transport_fragment_header::TransportFragmentHeaderStated> TransportMessageGatedChild6Stated for S {}

#[cfg(not(feature = "codec-fragment"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Stated {}

#[cfg(not(feature = "codec-fragment"))]
impl<S> TransportMessageGatedChild6Stated for S {}

#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Write: super::transport_fragment_header::TransportFragmentHeaderWrite {}

#[cfg(feature = "codec-fragment")]
impl<S: super::transport_fragment_header::TransportFragmentHeaderWrite> TransportMessageGatedChild6Write for S {}

#[cfg(not(feature = "codec-fragment"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Write {}

#[cfg(not(feature = "codec-fragment"))]
impl<S> TransportMessageGatedChild6Write for S {}

#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7: super::transport_join::TransportJoinStorage {}

#[cfg(feature = "codec-join")]
impl<S: super::transport_join::TransportJoinStorage> TransportMessageGatedChild7 for S {}

#[cfg(not(feature = "codec-join"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7 {}

#[cfg(not(feature = "codec-join"))]
impl<S> TransportMessageGatedChild7 for S {}

#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Lent: super::transport_join::TransportJoinLentStorage {}

#[cfg(feature = "codec-join")]
impl<S: super::transport_join::TransportJoinLentStorage> TransportMessageGatedChild7Lent for S {}

#[cfg(not(feature = "codec-join"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Lent {}

#[cfg(not(feature = "codec-join"))]
impl<S> TransportMessageGatedChild7Lent for S {}

#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7From<'f>: super::transport_join::TransportJoinFrom<'f> {}

#[cfg(feature = "codec-join")]
impl<'f, S: super::transport_join::TransportJoinFrom<'f>> TransportMessageGatedChild7From<'f> for S {}

#[cfg(not(feature = "codec-join"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7From<'f> {}

#[cfg(not(feature = "codec-join"))]
impl<S> TransportMessageGatedChild7From<'_> for S {}

#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Stated: super::transport_join::TransportJoinStated {}

#[cfg(feature = "codec-join")]
impl<S: super::transport_join::TransportJoinStated> TransportMessageGatedChild7Stated for S {}

#[cfg(not(feature = "codec-join"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Stated {}

#[cfg(not(feature = "codec-join"))]
impl<S> TransportMessageGatedChild7Stated for S {}

#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Write: super::transport_join::TransportJoinWrite {}

#[cfg(feature = "codec-join")]
impl<S: super::transport_join::TransportJoinWrite> TransportMessageGatedChild7Write for S {}

#[cfg(not(feature = "codec-join"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Write {}

#[cfg(not(feature = "codec-join"))]
impl<S> TransportMessageGatedChild7Write for S {}

/// What `TransportMessageIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait TransportMessageStorage: ::core::fmt::Debug + Clone + PartialEq + super::transport_oam::TransportOamStorage + TransportMessageGatedChild1 + TransportMessageGatedChild2 + TransportMessageGatedChild3 + TransportMessageGatedChild4 + super::transport_frame_header::TransportFrameHeaderStorage + TransportMessageGatedChild6 + TransportMessageGatedChild7 {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::transport_oam::TransportOamStorage + TransportMessageGatedChild1 + TransportMessageGatedChild2 + TransportMessageGatedChild3 + TransportMessageGatedChild4 + super::transport_frame_header::TransportFrameHeaderStorage + TransportMessageGatedChild6 + TransportMessageGatedChild7> TransportMessageStorage for S {}

/// What `TransportMessageIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `TransportMessage` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait TransportMessageLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::transport_oam::TransportOamLentStorage + TransportMessageGatedChild1Lent + TransportMessageGatedChild2Lent + TransportMessageGatedChild3Lent + TransportMessageGatedChild4Lent + super::transport_frame_header::TransportFrameHeaderLentStorage + TransportMessageGatedChild6Lent + TransportMessageGatedChild7Lent {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::transport_oam::TransportOamLentStorage + TransportMessageGatedChild1Lent + TransportMessageGatedChild2Lent + TransportMessageGatedChild3Lent + TransportMessageGatedChild4Lent + super::transport_frame_header::TransportFrameHeaderLentStorage + TransportMessageGatedChild6Lent + TransportMessageGatedChild7Lent> TransportMessageLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside TransportMessageStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (TransportMessageStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait TransportMessageFrom<'f>: TransportMessageStorage + super::transport_oam::TransportOamFrom<'f> + TransportMessageGatedChild1From<'f> + TransportMessageGatedChild2From<'f> + TransportMessageGatedChild3From<'f> + TransportMessageGatedChild4From<'f> + super::transport_frame_header::TransportFrameHeaderFrom<'f> + TransportMessageGatedChild6From<'f> + TransportMessageGatedChild7From<'f> {
    /// Read a `TransportMessageIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> TransportMessageIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut TransportMessageIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: TransportMessageStorage + super::transport_oam::TransportOamFrom<'f> + TransportMessageGatedChild1From<'f> + TransportMessageGatedChild2From<'f> + TransportMessageGatedChild3From<'f> + TransportMessageGatedChild4From<'f> + super::transport_frame_header::TransportFrameHeaderFrom<'f> + TransportMessageGatedChild6From<'f> + TransportMessageGatedChild7From<'f>> TransportMessageFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> TransportMessageIn<S> {
        TransportMessageIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut TransportMessageIn<S>) {
        TransportMessageIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `TransportMessageIn`, or of a codec it holds, asks of a
/// storage profile beside TransportMessageStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait TransportMessageStated: TransportMessageStorage + ::sce_forge_runtime::table::StatedProfile + super::transport_oam::TransportOamStated + TransportMessageGatedChild1Stated + TransportMessageGatedChild2Stated + TransportMessageGatedChild3Stated + TransportMessageGatedChild4Stated + super::transport_frame_header::TransportFrameHeaderStated + TransportMessageGatedChild6Stated + TransportMessageGatedChild7Stated {}

impl<S: TransportMessageStorage + ::sce_forge_runtime::table::StatedProfile + super::transport_oam::TransportOamStated + TransportMessageGatedChild1Stated + TransportMessageGatedChild2Stated + TransportMessageGatedChild3Stated + TransportMessageGatedChild4Stated + super::transport_frame_header::TransportFrameHeaderStated + TransportMessageGatedChild6Stated + TransportMessageGatedChild7Stated> TransportMessageStated for S {}

/// What an encode of `TransportMessageIn` asks of a storage profile beside
/// TransportMessageStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (TransportMessageStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait TransportMessageWrite: TransportMessageStorage + super::transport_oam::TransportOamWrite + TransportMessageGatedChild1Write + TransportMessageGatedChild2Write + TransportMessageGatedChild3Write + TransportMessageGatedChild4Write + super::transport_frame_header::TransportFrameHeaderWrite + TransportMessageGatedChild6Write + TransportMessageGatedChild7Write {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &TransportMessageIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: TransportMessageStorage + super::transport_oam::TransportOamWrite + TransportMessageGatedChild1Write + TransportMessageGatedChild2Write + TransportMessageGatedChild3Write + TransportMessageGatedChild4Write + super::transport_frame_header::TransportFrameHeaderWrite + TransportMessageGatedChild6Write + TransportMessageGatedChild7Write> TransportMessageWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &TransportMessageIn<S>, w: &mut K) -> Result<(), K::Error> {
        TransportMessageWire::write_printed(value, w)
    }
}
// `TransportMessageIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `TransportMessage<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `TransportMessageOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct TransportMessageIn<S: TransportMessageStorage> {
    pub body: TransportMessageVariantIn<S>,
}

// No eager form at the default profile: `Lent<'a>` holds each list as `Inline`
// does, and `Inline` holds no list whose protocol states no bound
// (docs/adr/0077 §7). Name the eager form at a profile that holds its lists,
// `TransportMessageIn<Lent<'a, D>>`.

/// The value at a profile that holds its bytes and text, named
/// with the profile: the build's default on the heap-free tier is `Inline`, which
/// holds no field whose protocol states no bound (docs/adr/0077 §7).
#[allow(dead_code)]
pub type TransportMessageOwned<S> = TransportMessageIn<S>;

impl<S: TransportMessageStorage> Default for TransportMessageIn<S> {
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
pub enum TransportMessageVariantIn<S: TransportMessageStorage> {
    CodecZenohTransportOam(TransportOamOwned<S>),
    #[cfg(feature = "codec-init-body")]
    CodecZenohTransportInit(TransportInitOwned<S>),
    #[cfg(feature = "codec-open-body")]
    CodecZenohTransportOpen(TransportOpenOwned<S>),
    #[cfg(feature = "codec-close")]
    CodecZenohTransportClose(TransportCloseOwned<S>),
    #[cfg(feature = "codec-keep-alive")]
    CodecZenohTransportKeepAlive(TransportKeepAliveOwned<S>),
    CodecZenohTransportFrameHeader(TransportFrameHeaderOwned<S>),
    #[cfg(feature = "codec-fragment")]
    CodecZenohTransportFragmentHeader(TransportFragmentHeaderOwned<S>),
    #[cfg(feature = "codec-join")]
    CodecZenohTransportJoin(TransportJoinOwned<S>),
    Default {
        tag: TransportMessageUnknownTag,
        body: TransportOamOwned<S>,
    },
}


#[allow(dead_code)]
pub type TransportMessageOwnedVariant<S> = TransportMessageVariantIn<S>;

impl<S: TransportMessageStorage> Default for TransportMessageVariantIn<S> {
    fn default() -> Self {
        // RFC variant-default-uniformity: pick the declared default
        // arm (`<sce:arm default="true"/>`) so a freshly-constructed
        // envelope round-trips byte-exactly through `encode() ->
        // decode()` — pairs with the inner codec's `<sce:flag value=>`
        // -baked `Default::default()` to close the dispatch loop.
        Self::CodecZenohTransportOam(TransportOamOwned::<S>::default())
    }
}

// `TransportMessage` is not a table of its value's layout (docs/adr/0180, D1):
// its variant's tag is a byte its arm's body reads again, which no table states, so every build reads and writes it by its printed body.

// `TransportMessage` by the size model (docs/adr/0203): printed: no table states it, since its variant's tag is a byte its arm's body reads again, which no table states.

#[allow(dead_code)]
impl<S: TransportMessageStorage> TransportMessageIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: TransportMessageFrom<'f> {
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: TransportMessageFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: TransportMessageFrom<'f> {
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
            0u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportOam(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportOam(TransportOamOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportOam(_b) = &mut _out.body {
                    TransportOamOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(feature = "codec-init-body")]
            1u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportInit(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportInit(TransportInitOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportInit(_b) = &mut _out.body {
                    TransportInitOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-init-body"))]
            1u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-open-body")]
            2u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportOpen(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportOpen(TransportOpenOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportOpen(_b) = &mut _out.body {
                    TransportOpenOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-open-body"))]
            2u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-close")]
            3u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportClose(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportClose(TransportCloseOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportClose(_b) = &mut _out.body {
                    TransportCloseOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-close"))]
            3u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-keep-alive")]
            4u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportKeepAlive(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportKeepAlive(TransportKeepAliveOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportKeepAlive(_b) = &mut _out.body {
                    TransportKeepAliveOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-keep-alive"))]
            4u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            5u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportFrameHeader(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportFrameHeader(TransportFrameHeaderOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportFrameHeader(_b) = &mut _out.body {
                    TransportFrameHeaderOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(feature = "codec-fragment")]
            6u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportFragmentHeader(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportFragmentHeader(TransportFragmentHeaderOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportFragmentHeader(_b) = &mut _out.body {
                    TransportFragmentHeaderOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-fragment"))]
            6u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-join")]
            7u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageVariantIn::CodecZenohTransportJoin(_)) {
                    _out.body = TransportMessageVariantIn::CodecZenohTransportJoin(TransportJoinOwned::<S>::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportJoin(_b) = &mut _out.body {
                    TransportJoinOwned::<S>::read_into(cursor, _b);
                }
            }
            #[cfg(not(feature = "codec-join"))]
            7u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            other => {
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = TransportMessageUnknownTag(other);
                } else {
                    _out.body = TransportMessageVariantIn::Default {
                        tag: TransportMessageUnknownTag(other),
                        body: TransportOamOwned::<S>::default(),
                    };
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::Default { body: _b, .. } = &mut _out.body {
                    TransportOamOwned::<S>::read_into(cursor, _b);
                }
            }
        }

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: TransportMessageFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: TransportMessageWrite {
        TransportMessageWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: TransportMessageWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `TransportMessage`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `TransportMessage` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum TransportMessageVariantForm<'s, A0: ?Sized, #[cfg(feature = "codec-init-body")] A1: ?Sized, #[cfg(feature = "codec-open-body")] A2: ?Sized, #[cfg(feature = "codec-close")] A3: ?Sized, #[cfg(feature = "codec-keep-alive")] A4: ?Sized, A5: ?Sized, #[cfg(feature = "codec-fragment")] A6: ?Sized, #[cfg(feature = "codec-join")] A7: ?Sized, D: ?Sized> {
    CodecZenohTransportOam(&'s A0),
    #[cfg(feature = "codec-init-body")]
    CodecZenohTransportInit(&'s A1),
    #[cfg(feature = "codec-open-body")]
    CodecZenohTransportOpen(&'s A2),
    #[cfg(feature = "codec-close")]
    CodecZenohTransportClose(&'s A3),
    #[cfg(feature = "codec-keep-alive")]
    CodecZenohTransportKeepAlive(&'s A4),
    CodecZenohTransportFrameHeader(&'s A5),
    #[cfg(feature = "codec-fragment")]
    CodecZenohTransportFragmentHeader(&'s A6),
    #[cfg(feature = "codec-join")]
    CodecZenohTransportJoin(&'s A7),
    Default { tag: TransportMessageUnknownTag, body: &'s D },
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A3, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
impl<'s, A0: ?Sized, A1: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A3, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A4, A5, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A4, A5, A6, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A2, A3, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A4, A5, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

#[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, A3: ?Sized, A4: ?Sized, A5: ?Sized, A6: ?Sized, A7: ?Sized, D: ?Sized> TransportMessageVariantForm<'s, A0, A1, A2, A3, A4, A5, A6, A7, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohTransportOam(_) => 0,
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_) => 1,
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_) => 2,
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_) => 3,
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_) => 4,
            Self::CodecZenohTransportFrameHeader(_) => 5,
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_) => 6,
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_) => 7,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `TransportMessage` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`TransportMessageWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`TransportMessageSource`], by filling the
/// parts ([`TransportMessageParts::of`]).
#[doc(hidden)]
pub trait TransportMessageEnvelopeForm: ::sce_forge_runtime::__private::Form {
}

/// The forms of `TransportMessage` its printed body writes: their fields
/// ([`TransportMessageEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`TransportMessageSource`], by filling the
/// parts ([`TransportMessageParts::of`]).
#[doc(hidden)]
pub trait TransportMessageForm: TransportMessageEnvelopeForm {
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: TransportMessageEnvelopeForm + ?Sized> TransportMessageEnvelopeForm for &T {
}

impl<T: TransportMessageForm + ?Sized> TransportMessageForm for &T {
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        (**self).body()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `TransportMessage` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`TransportMessageParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait TransportMessageEnvelopeSource {
}

/// What a value of `TransportMessage` says: its presented fields ([`TransportMessageEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait TransportMessageSource: TransportMessageEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> TransportMessagePartsBody<'_>;
}

/// The arm of `TransportMessage`'s variant that [`TransportMessageParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum TransportMessagePartsBody<'a> {
    CodecZenohTransportOam(super::transport_oam::TransportOamParts<'a>) = 0,
    #[cfg(feature = "codec-init-body")]
    CodecZenohTransportInit(super::transport_init::TransportInitParts<'a>) = 1,
    #[cfg(feature = "codec-open-body")]
    CodecZenohTransportOpen(super::transport_open::TransportOpenParts<'a>) = 2,
    #[cfg(feature = "codec-close")]
    CodecZenohTransportClose(super::transport_close::TransportCloseParts<'a>) = 3,
    #[cfg(feature = "codec-keep-alive")]
    CodecZenohTransportKeepAlive(super::transport_keep_alive::TransportKeepAliveParts<'a>) = 4,
    CodecZenohTransportFrameHeader(super::transport_frame_header::TransportFrameHeaderParts<'a>) = 5,
    #[cfg(feature = "codec-fragment")]
    CodecZenohTransportFragmentHeader(super::transport_fragment_header::TransportFragmentHeaderParts<'a>) = 6,
    #[cfg(feature = "codec-join")]
    CodecZenohTransportJoin(super::transport_join::TransportJoinParts<'a>) = 7,
    /// The tag the grammar could not name, and the body it holds.
    Default { tag: TransportMessageUnknownTag, body: super::transport_oam::TransportOamParts<'a> } = 8,
}

/// A value of `TransportMessage` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct TransportMessageParts<'a> {
    /// The arm of the variant this value holds.
    pub body: TransportMessagePartsBody<'a>,
}

/// The fields of [`TransportMessageParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct TransportMessageEnvelopeParts {
}

impl<'a> ::sce_forge_runtime::__private::Form for TransportMessageParts<'a> {}

impl ::sce_forge_runtime::__private::Form for TransportMessageEnvelopeParts {}

impl<'a> TransportMessageEnvelopeForm for TransportMessageParts<'a> {
}

impl<'a> TransportMessageForm for TransportMessageParts<'a> {
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessagePartsBody::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessagePartsBody::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessagePartsBody::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessagePartsBody::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessagePartsBody::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessagePartsBody::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessagePartsBody::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessagePartsBody::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessagePartsBody::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        TransportMessageWire::write_printed(self, w)
    }
}

impl TransportMessageEnvelopeForm for TransportMessageEnvelopeParts {
}

#[allow(dead_code)]
impl<'a> TransportMessageParts<'a> {
    /// The parts of what `src` says, each accessor of [`TransportMessageSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: TransportMessageSource + ?Sized>(src: &'a S) -> Self {
        Self {
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        TransportMessageWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl TransportMessageEnvelopeParts {
    /// The parts of what `src` says, each accessor of [`TransportMessageEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: TransportMessageEnvelopeSource + ?Sized>(_src: &S) -> Self {
        Self {
        }
    }
}

#[allow(dead_code)]
impl<'a> TransportMessageParts<'a> {
    /// The least value of `TransportMessage`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        body: TransportMessagePartsBody::CodecZenohTransportOam(<super::transport_oam::TransportOamParts<'a>>::VACANT),
    };
}

impl<S: TransportMessageWrite> ::sce_forge_runtime::__private::Form for TransportMessageOwned<S> {}

impl<S: TransportMessageWrite> TransportMessageEnvelopeForm for TransportMessageOwned<S> {
}

impl<S: TransportMessageWrite> TransportMessageForm for TransportMessageOwned<S> {
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageOwnedVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        TransportMessageWire::write_printed(self, w)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for TransportMessageView<'a> {}

impl<'a> TransportMessageEnvelopeForm for TransportMessageView<'a> {
}

impl<'a> TransportMessageForm for TransportMessageView<'a> {
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", not(feature = "codec-open-body")))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", not(feature = "codec-keep-alive"), feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", not(feature = "codec-join"), feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", not(feature = "codec-init-body"), feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", not(feature = "codec-fragment"), feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(not(feature = "codec-close"), feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[cfg(all(feature = "codec-close", feature = "codec-fragment", feature = "codec-init-body", feature = "codec-join", feature = "codec-keep-alive", feature = "codec-open-body"))]
    fn body(&self) -> TransportMessageVariantForm<'_, impl super::transport_oam::TransportOamForm, impl super::transport_init::TransportInitForm, impl super::transport_open::TransportOpenForm, impl super::transport_close::TransportCloseForm, impl super::transport_keep_alive::TransportKeepAliveForm, impl super::transport_frame_header::TransportFrameHeaderForm, impl super::transport_fragment_header::TransportFragmentHeaderForm, impl super::transport_join::TransportJoinForm, impl super::transport_oam::TransportOamForm> {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => TransportMessageVariantForm::CodecZenohTransportOam(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => TransportMessageVariantForm::CodecZenohTransportInit(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => TransportMessageVariantForm::CodecZenohTransportOpen(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => TransportMessageVariantForm::CodecZenohTransportClose(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b),
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => TransportMessageVariantForm::CodecZenohTransportJoin(_b),
            TransportMessageViewVariant::Default { tag, body } => TransportMessageVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        TransportMessageWire::write_printed(self, w)
    }
}

/// The codec `TransportMessage` itself: what writes a form of its value (its value,
/// its view or its parts, [`TransportMessageParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TransportMessageWire;

#[allow(dead_code)]
impl TransportMessageWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `TransportMessage::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: TransportMessageForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The tag of the arm `src` holds ([`TransportMessageVariantForm::tag`]).
    pub fn tag_of<S: TransportMessageForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: TransportMessageForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        match src.body() {
            TransportMessageVariantForm::CodecZenohTransportOam(_b) => super::transport_oam::TransportOamForm::write_form(_b, w)?,
            #[cfg(feature = "codec-init-body")]
            TransportMessageVariantForm::CodecZenohTransportInit(_b) => super::transport_init::TransportInitForm::write_form(_b, w)?,
            #[cfg(feature = "codec-open-body")]
            TransportMessageVariantForm::CodecZenohTransportOpen(_b) => super::transport_open::TransportOpenForm::write_form(_b, w)?,
            #[cfg(feature = "codec-close")]
            TransportMessageVariantForm::CodecZenohTransportClose(_b) => super::transport_close::TransportCloseForm::write_form(_b, w)?,
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b) => super::transport_keep_alive::TransportKeepAliveForm::write_form(_b, w)?,
            TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b) => super::transport_frame_header::TransportFrameHeaderForm::write_form(_b, w)?,
            #[cfg(feature = "codec-fragment")]
            TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b) => super::transport_fragment_header::TransportFragmentHeaderForm::write_form(_b, w)?,
            #[cfg(feature = "codec-join")]
            TransportMessageVariantForm::CodecZenohTransportJoin(_b) => super::transport_join::TransportJoinForm::write_form(_b, w)?,
            TransportMessageVariantForm::Default { body: _b, .. } => super::transport_oam::TransportOamForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of<S: TransportMessageForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        _n += match src.body() {
            TransportMessageVariantForm::CodecZenohTransportOam(_b) => super::transport_oam::TransportOamWire::size_of(_b),
            #[cfg(feature = "codec-init-body")]
            TransportMessageVariantForm::CodecZenohTransportInit(_b) => super::transport_init::TransportInitWire::size_of(_b),
            #[cfg(feature = "codec-open-body")]
            TransportMessageVariantForm::CodecZenohTransportOpen(_b) => super::transport_open::TransportOpenWire::size_of(_b),
            #[cfg(feature = "codec-close")]
            TransportMessageVariantForm::CodecZenohTransportClose(_b) => super::transport_close::TransportCloseWire::size_of(_b),
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageVariantForm::CodecZenohTransportKeepAlive(_b) => super::transport_keep_alive::TransportKeepAliveWire::size_of(_b),
            TransportMessageVariantForm::CodecZenohTransportFrameHeader(_b) => super::transport_frame_header::TransportFrameHeaderWire::size_of(_b),
            #[cfg(feature = "codec-fragment")]
            TransportMessageVariantForm::CodecZenohTransportFragmentHeader(_b) => super::transport_fragment_header::TransportFragmentHeaderWire::size_of(_b),
            #[cfg(feature = "codec-join")]
            TransportMessageVariantForm::CodecZenohTransportJoin(_b) => super::transport_join::TransportJoinWire::size_of(_b),
            TransportMessageVariantForm::Default { body: _b, .. } => super::transport_oam::TransportOamWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportOam`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_transport_oam<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_oam::TransportOamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_oam(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_oam`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_transport_oam<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_oam::TransportOamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_oam::TransportOamForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_oam`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_transport_oam(src: &TransportMessageEnvelopeParts, body: &super::transport_oam::TransportOamParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_oam::TransportOamWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportInit`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-init-body")]
    pub fn encode_codec_zenoh_transport_init<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_init::TransportInitParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_init(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_init`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-init-body")]
    pub fn write_codec_zenoh_transport_init<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_init::TransportInitParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_init::TransportInitForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_init`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-init-body")]
    pub fn count_codec_zenoh_transport_init(src: &TransportMessageEnvelopeParts, body: &super::transport_init::TransportInitParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_init::TransportInitWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportOpen`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-open-body")]
    pub fn encode_codec_zenoh_transport_open<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_open::TransportOpenParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_open(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_open`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-open-body")]
    pub fn write_codec_zenoh_transport_open<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_open::TransportOpenParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_open::TransportOpenForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_open`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-open-body")]
    pub fn count_codec_zenoh_transport_open(src: &TransportMessageEnvelopeParts, body: &super::transport_open::TransportOpenParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_open::TransportOpenWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportClose`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-close")]
    pub fn encode_codec_zenoh_transport_close<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_close::TransportCloseParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_close(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_close`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-close")]
    pub fn write_codec_zenoh_transport_close<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_close::TransportCloseParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_close::TransportCloseForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_close`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-close")]
    pub fn count_codec_zenoh_transport_close(src: &TransportMessageEnvelopeParts, body: &super::transport_close::TransportCloseParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_close::TransportCloseWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportKeepAlive`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-keep-alive")]
    pub fn encode_codec_zenoh_transport_keep_alive<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_keep_alive::TransportKeepAliveParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_keep_alive(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_keep_alive`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-keep-alive")]
    pub fn write_codec_zenoh_transport_keep_alive<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_keep_alive::TransportKeepAliveParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_keep_alive::TransportKeepAliveForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_keep_alive`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-keep-alive")]
    pub fn count_codec_zenoh_transport_keep_alive(src: &TransportMessageEnvelopeParts, body: &super::transport_keep_alive::TransportKeepAliveParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_keep_alive::TransportKeepAliveWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportFrameHeader`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_transport_frame_header<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_frame_header::TransportFrameHeaderParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_frame_header(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_frame_header`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_transport_frame_header<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_frame_header::TransportFrameHeaderParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_frame_header::TransportFrameHeaderForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_frame_header`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_transport_frame_header(src: &TransportMessageEnvelopeParts, body: &super::transport_frame_header::TransportFrameHeaderParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_frame_header::TransportFrameHeaderWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportFragmentHeader`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-fragment")]
    pub fn encode_codec_zenoh_transport_fragment_header<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_fragment_header::TransportFragmentHeaderParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_fragment_header(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_fragment_header`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-fragment")]
    pub fn write_codec_zenoh_transport_fragment_header<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_fragment_header::TransportFragmentHeaderParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_fragment_header::TransportFragmentHeaderForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_fragment_header`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-fragment")]
    pub fn count_codec_zenoh_transport_fragment_header(src: &TransportMessageEnvelopeParts, body: &super::transport_fragment_header::TransportFragmentHeaderParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_fragment_header::TransportFragmentHeaderWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `TransportMessagePartsBody::CodecZenohTransportJoin`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    #[cfg(feature = "codec-join")]
    pub fn encode_codec_zenoh_transport_join<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_join::TransportJoinParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_transport_join(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_transport_join`] without the guard a parent has already made.
    #[doc(hidden)]
    #[cfg(feature = "codec-join")]
    pub fn write_codec_zenoh_transport_join<K: SceSink>(src: &TransportMessageEnvelopeParts, body: &super::transport_join::TransportJoinParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::transport_join::TransportJoinForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_transport_join`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    #[cfg(feature = "codec-join")]
    pub fn count_codec_zenoh_transport_join(src: &TransportMessageEnvelopeParts, body: &super::transport_join::TransportJoinParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::transport_join::TransportJoinWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the default arm, whose tag is `tag`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<K: SceSink>(src: &TransportMessageEnvelopeParts, tag: TransportMessageUnknownTag, body: &super::transport_oam::TransportOamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, tag, body, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<K: SceSink>(src: &TransportMessageEnvelopeParts, tag: TransportMessageUnknownTag, body: &super::transport_oam::TransportOamParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        let _ = tag;
        super::transport_oam::TransportOamForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_default(src: &TransportMessageEnvelopeParts, tag: TransportMessageUnknownTag, body: &super::transport_oam::TransportOamParts<'_>) -> usize {
        let _ = src;
        let _ = tag;
        let mut _n: usize = 0;
        _n += super::transport_oam::TransportOamWire::size_of(body);
        _n
    }
}

impl<S: TransportMessageForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for TransportMessageWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as TransportMessageForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl TransportMessageWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: TransportMessageForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: TransportMessageForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as TransportMessageForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedHook0<'f>: super::transport_init::TransportInitHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::transport_init::TransportInitHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::transport_init::TransportInitHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::transport_init::TransportInitHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::transport_init::TransportInitHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-init-body")]
impl<'f, H: ?Sized + super::transport_init::TransportInitHook<'f>> TransportMessageGatedHook0<'f> for H {}

#[cfg(not(feature = "codec-init-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedHook0<'f> {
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

#[cfg(not(feature = "codec-init-body"))]
impl<'f, H: ?Sized> TransportMessageGatedHook0<'f> for H {}

#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedHook1<'f>: super::transport_open::TransportOpenHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::transport_open::TransportOpenHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::transport_open::TransportOpenHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::transport_open::TransportOpenHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::transport_open::TransportOpenHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-open-body")]
impl<'f, H: ?Sized + super::transport_open::TransportOpenHook<'f>> TransportMessageGatedHook1<'f> for H {}

#[cfg(not(feature = "codec-open-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedHook1<'f> {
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

#[cfg(not(feature = "codec-open-body"))]
impl<'f, H: ?Sized> TransportMessageGatedHook1<'f> for H {}

#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub trait TransportMessageGatedHook2<'f>: super::transport_close::TransportCloseHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::transport_close::TransportCloseHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::transport_close::TransportCloseHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::transport_close::TransportCloseHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::transport_close::TransportCloseHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-close")]
impl<'f, H: ?Sized + super::transport_close::TransportCloseHook<'f>> TransportMessageGatedHook2<'f> for H {}

#[cfg(not(feature = "codec-close"))]
#[allow(dead_code)]
pub trait TransportMessageGatedHook2<'f> {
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

#[cfg(not(feature = "codec-close"))]
impl<'f, H: ?Sized> TransportMessageGatedHook2<'f> for H {}

#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub trait TransportMessageGatedHook3<'f>: super::transport_keep_alive::TransportKeepAliveHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::transport_keep_alive::TransportKeepAliveHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::transport_keep_alive::TransportKeepAliveHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::transport_keep_alive::TransportKeepAliveHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::transport_keep_alive::TransportKeepAliveHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-keep-alive")]
impl<'f, H: ?Sized + super::transport_keep_alive::TransportKeepAliveHook<'f>> TransportMessageGatedHook3<'f> for H {}

#[cfg(not(feature = "codec-keep-alive"))]
#[allow(dead_code)]
pub trait TransportMessageGatedHook3<'f> {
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

#[cfg(not(feature = "codec-keep-alive"))]
impl<'f, H: ?Sized> TransportMessageGatedHook3<'f> for H {}

#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub trait TransportMessageGatedHook4<'f>: super::transport_fragment_header::TransportFragmentHeaderHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::transport_fragment_header::TransportFragmentHeaderHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::transport_fragment_header::TransportFragmentHeaderHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::transport_fragment_header::TransportFragmentHeaderHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::transport_fragment_header::TransportFragmentHeaderHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-fragment")]
impl<'f, H: ?Sized + super::transport_fragment_header::TransportFragmentHeaderHook<'f>> TransportMessageGatedHook4<'f> for H {}

#[cfg(not(feature = "codec-fragment"))]
#[allow(dead_code)]
pub trait TransportMessageGatedHook4<'f> {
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

#[cfg(not(feature = "codec-fragment"))]
impl<'f, H: ?Sized> TransportMessageGatedHook4<'f> for H {}

#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub trait TransportMessageGatedHook5<'f>: super::transport_join::TransportJoinHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::transport_join::TransportJoinHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::transport_join::TransportJoinHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::transport_join::TransportJoinHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::transport_join::TransportJoinHook<'f>>::table_refused(self, entry, site, refused)
    }
}

#[cfg(feature = "codec-join")]
impl<'f, H: ?Sized + super::transport_join::TransportJoinHook<'f>> TransportMessageGatedHook5<'f> for H {}

#[cfg(not(feature = "codec-join"))]
#[allow(dead_code)]
pub trait TransportMessageGatedHook5<'f> {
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

#[cfg(not(feature = "codec-join"))]
impl<'f, H: ?Sized> TransportMessageGatedHook5<'f> for H {}

/// What a read of `TransportMessageView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait TransportMessageHook<'f>: super::transport_oam::TransportOamHook<'f> + TransportMessageGatedHook0<'f> + TransportMessageGatedHook1<'f> + TransportMessageGatedHook2<'f> + TransportMessageGatedHook3<'f> + super::transport_frame_header::TransportFrameHeaderHook<'f> + TransportMessageGatedHook4<'f> + TransportMessageGatedHook5<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::transport_oam::TransportOamHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as TransportMessageGatedHook0<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as TransportMessageGatedHook1<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as TransportMessageGatedHook2<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as TransportMessageGatedHook3<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::transport_frame_header::TransportFrameHeaderHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as TransportMessageGatedHook4<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as TransportMessageGatedHook5<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::transport_oam::TransportOamHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as TransportMessageGatedHook0<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as TransportMessageGatedHook1<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as TransportMessageGatedHook2<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as TransportMessageGatedHook3<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::transport_frame_header::TransportFrameHeaderHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as TransportMessageGatedHook4<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as TransportMessageGatedHook5<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::transport_oam::TransportOamHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as TransportMessageGatedHook0<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as TransportMessageGatedHook1<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as TransportMessageGatedHook2<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as TransportMessageGatedHook3<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::transport_frame_header::TransportFrameHeaderHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as TransportMessageGatedHook4<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as TransportMessageGatedHook5<'f>>::table_admission(self, entry, site) {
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
        <Self as super::transport_oam::TransportOamHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as TransportMessageGatedHook0<'f>>::table_refused(self, entry, site, refused)
            || <Self as TransportMessageGatedHook1<'f>>::table_refused(self, entry, site, refused)
            || <Self as TransportMessageGatedHook2<'f>>::table_refused(self, entry, site, refused)
            || <Self as TransportMessageGatedHook3<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::transport_frame_header::TransportFrameHeaderHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as TransportMessageGatedHook4<'f>>::table_refused(self, entry, site, refused)
            || <Self as TransportMessageGatedHook5<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> TransportMessageHook<'f> for H where H: super::transport_oam::TransportOamHook<'f> + TransportMessageGatedHook0<'f> + TransportMessageGatedHook1<'f> + TransportMessageGatedHook2<'f> + TransportMessageGatedHook3<'f> + super::transport_frame_header::TransportFrameHeaderHook<'f> + TransportMessageGatedHook4<'f> + TransportMessageGatedHook5<'f> {}

/// A `TransportMessageHook` as the hook the table of `TransportMessageView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct TransportMessageTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + TransportMessageHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for TransportMessageTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as TransportMessageHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as TransportMessageHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as TransportMessageHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as TransportMessageHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `TransportMessage` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct TransportMessageWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for TransportMessageWalk {
    type Entry<'b> = TransportMessageView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        TransportMessageView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: TransportMessageHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for TransportMessageWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        TransportMessageView::read_with(_r, _h)
    }
}

/// The number each carrier of `TransportMessage` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for TransportMessageView<'a> {
    #[inline]
    fn carrier(&self, _field: u8) -> u64 {
        0
    }
}
// `TransportMessageView` is what a decode of `TransportMessage` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `TransportMessage` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `TransportMessage::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum TransportMessageViewVariant<'a> {
    CodecZenohTransportOam(TransportOamView<'a>),
    #[cfg(feature = "codec-init-body")]
    CodecZenohTransportInit(TransportInitView<'a>),
    #[cfg(feature = "codec-open-body")]
    CodecZenohTransportOpen(TransportOpenView<'a>),
    #[cfg(feature = "codec-close")]
    CodecZenohTransportClose(TransportCloseView<'a>),
    #[cfg(feature = "codec-keep-alive")]
    CodecZenohTransportKeepAlive(TransportKeepAliveView<'a>),
    CodecZenohTransportFrameHeader(TransportFrameHeaderView<'a>),
    #[cfg(feature = "codec-fragment")]
    CodecZenohTransportFragmentHeader(TransportFragmentHeaderView<'a>),
    #[cfg(feature = "codec-join")]
    CodecZenohTransportJoin(TransportJoinView<'a>),
    Default {
        tag: TransportMessageUnknownTag,
        body: TransportOamView<'a>,
    },
}

impl<'a> Default for TransportMessageViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohTransportOam(TransportOamView::default())
    }
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct TransportMessageView<'a> {
    pub body: TransportMessageViewVariant<'a>,
}
#[allow(dead_code)]
impl<'a> TransportMessageView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`TransportMessageIn::decode`], held as a view. On success the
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
    pub fn read_with<H: TransportMessageHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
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
    pub fn read_into_with<H: TransportMessageHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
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
            0u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportOam(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportOam(TransportOamView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportOam(_b) = &mut _out.body {
                    TransportOamView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(feature = "codec-init-body")]
            1u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportInit(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportInit(TransportInitView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportInit(_b) = &mut _out.body {
                    TransportInitView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-init-body"))]
            1u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-open-body")]
            2u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportOpen(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportOpen(TransportOpenView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportOpen(_b) = &mut _out.body {
                    TransportOpenView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-open-body"))]
            2u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-close")]
            3u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportClose(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportClose(TransportCloseView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportClose(_b) = &mut _out.body {
                    TransportCloseView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-close"))]
            3u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-keep-alive")]
            4u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportKeepAlive(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportKeepAlive(TransportKeepAliveView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) = &mut _out.body {
                    TransportKeepAliveView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-keep-alive"))]
            4u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            5u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportFrameHeader(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportFrameHeader(TransportFrameHeaderView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) = &mut _out.body {
                    TransportFrameHeaderView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(feature = "codec-fragment")]
            6u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportFragmentHeader(TransportFragmentHeaderView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) = &mut _out.body {
                    TransportFragmentHeaderView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-fragment"))]
            6u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            #[cfg(feature = "codec-join")]
            7u8 => {
                #[allow(unreachable_patterns)]
                if !matches!(_out.body, TransportMessageViewVariant::CodecZenohTransportJoin(_)) {
                    _out.body = TransportMessageViewVariant::CodecZenohTransportJoin(TransportJoinView::default());
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::CodecZenohTransportJoin(_b) = &mut _out.body {
                    TransportJoinView::read_into_with(cursor, _b, _hook);
                }
            }
            #[cfg(not(feature = "codec-join"))]
            7u8 => cursor.fail(CodecError::VariantArmNotBuilt),
            other => {
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::Default { tag: _t, .. } = &mut _out.body {
                    *_t = TransportMessageUnknownTag(other);
                } else {
                    _out.body = TransportMessageViewVariant::Default {
                        tag: TransportMessageUnknownTag(other),
                        body: TransportOamView::default(),
                    };
                }
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageViewVariant::Default { body: _b, .. } = &mut _out.body {
                    TransportOamView::read_into_with(cursor, _b, _hook);
                }
            }
        }

    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: TransportMessageHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`TransportMessageIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut TransportMessageIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: TransportMessageLentStorage {
        match &self.body {
            TransportMessageViewVariant::CodecZenohTransportOam(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportOam(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportOam(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-init-body")]
            TransportMessageViewVariant::CodecZenohTransportInit(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportInit(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportInit(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-open-body")]
            TransportMessageViewVariant::CodecZenohTransportOpen(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportOpen(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportOpen(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-close")]
            TransportMessageViewVariant::CodecZenohTransportClose(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportClose(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportClose(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageViewVariant::CodecZenohTransportKeepAlive(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportKeepAlive(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportKeepAlive(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            TransportMessageViewVariant::CodecZenohTransportFrameHeader(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportFrameHeader(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportFrameHeader(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-fragment")]
            TransportMessageViewVariant::CodecZenohTransportFragmentHeader(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportFragmentHeader(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportFragmentHeader(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            #[cfg(feature = "codec-join")]
            TransportMessageViewVariant::CodecZenohTransportJoin(_b) => {
                _out.body = TransportMessageVariantIn::CodecZenohTransportJoin(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportJoin(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            TransportMessageViewVariant::Default { tag, body } => {
                _out.body = TransportMessageVariantIn::Default {
                    tag: *tag,
                    body: Default::default(),
                };
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::Default { body: _o, .. } = &mut _out.body {
                    body.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`TransportMessageIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        TransportMessageWire::encode_form(self, w)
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
// The frames of `TransportMessage` laid one after the other, read one record
// at a time: `next` peeks the tag of a record and hands out a handle of the arm
// it names, and the arm's view is read only when the handle is, so the stack
// under the call that reads it holds that arm's view and no other. A record
// handed out and not read is skipped as the arm it was handed out as, never as
// the view of every arm.

/// How a record of the arm `CodecZenohTransportOam` is read: as
/// [`TransportOamView`], from where the record starts.
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportOamRecord;

impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportOamRecord {
    type View<'f> = TransportOamView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportOamView::read_with(reader, &mut ())
    }
}

impl<'f, H: super::transport_oam::TransportOamHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportOamRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportOamView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohTransportInit` is read: as
/// [`TransportInitView`], from where the record starts.
#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportInitRecord;

#[cfg(feature = "codec-init-body")]
impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportInitRecord {
    type View<'f> = TransportInitView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportInitView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-init-body")]
impl<'f, H: super::transport_init::TransportInitHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportInitRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportInitView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohTransportOpen` is read: as
/// [`TransportOpenView`], from where the record starts.
#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportOpenRecord;

#[cfg(feature = "codec-open-body")]
impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportOpenRecord {
    type View<'f> = TransportOpenView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportOpenView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-open-body")]
impl<'f, H: super::transport_open::TransportOpenHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportOpenRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportOpenView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohTransportClose` is read: as
/// [`TransportCloseView`], from where the record starts.
#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportCloseRecord;

#[cfg(feature = "codec-close")]
impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportCloseRecord {
    type View<'f> = TransportCloseView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportCloseView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-close")]
impl<'f, H: super::transport_close::TransportCloseHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportCloseRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportCloseView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohTransportKeepAlive` is read: as
/// [`TransportKeepAliveView`], from where the record starts.
#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportKeepAliveRecord;

#[cfg(feature = "codec-keep-alive")]
impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportKeepAliveRecord {
    type View<'f> = TransportKeepAliveView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportKeepAliveView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-keep-alive")]
impl<'f, H: super::transport_keep_alive::TransportKeepAliveHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportKeepAliveRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportKeepAliveView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohTransportFrameHeader` is read: as
/// [`TransportFrameHeaderView`], from where the record starts.
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportFrameHeaderRecord;

impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportFrameHeaderRecord {
    type View<'f> = TransportFrameHeaderView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportFrameHeaderView::read_with(reader, &mut ())
    }
}

impl<'f, H: super::transport_frame_header::TransportFrameHeaderHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportFrameHeaderRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportFrameHeaderView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohTransportFragmentHeader` is read: as
/// [`TransportFragmentHeaderView`], from where the record starts.
#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportFragmentHeaderRecord;

#[cfg(feature = "codec-fragment")]
impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportFragmentHeaderRecord {
    type View<'f> = TransportFragmentHeaderView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportFragmentHeaderView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-fragment")]
impl<'f, H: super::transport_fragment_header::TransportFragmentHeaderHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportFragmentHeaderRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportFragmentHeaderView::read_with(reader, hook)
    }
}

/// How a record of the arm `CodecZenohTransportJoin` is read: as
/// [`TransportJoinView`], from where the record starts.
#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub struct TransportMessageCodecZenohTransportJoinRecord;

#[cfg(feature = "codec-join")]
impl ::sce_forge_runtime::codec::RecordRead for TransportMessageCodecZenohTransportJoinRecord {
    type View<'f> = TransportJoinView<'f>;

    #[inline]
    fn read<'f>(reader: &mut SceReader<'f>) -> Self::View<'f> {
        TransportJoinView::read_with(reader, &mut ())
    }
}

#[cfg(feature = "codec-join")]
impl<'f, H: super::transport_join::TransportJoinHook<'f>> ::sce_forge_runtime::codec::RecordReadWith<'f, H> for TransportMessageCodecZenohTransportJoinRecord {
    #[inline]
    fn read_with(reader: &mut SceReader<'f>, hook: &mut H) -> Self::View<'f> {
        TransportJoinView::read_with(reader, hook)
    }
}

/// One record of a [`TransportMessageRecords`], of the arm its tag names, not
/// yet read: a borrow of the reader and nothing else. `read()` reads the arm's
/// view and `read_with(hook)` shows `hook` each chain entry as it is read; a
/// record not read is skipped by the next `next`, as its own arm.
// Each arm is named by the codec the document names for it, the name the
// view's variant gives the same arm, so a consumer matches both by one name.
// With no default arm here, those names can share a prefix the generator did
// not choose and may not strip.
#[allow(dead_code, clippy::enum_variant_names)]
pub enum TransportMessageRecord<'r, 'f> {
    CodecZenohTransportOam(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportOamRecord>),
    #[cfg(feature = "codec-init-body")]
    CodecZenohTransportInit(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportInitRecord>),
    #[cfg(feature = "codec-open-body")]
    CodecZenohTransportOpen(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportOpenRecord>),
    #[cfg(feature = "codec-close")]
    CodecZenohTransportClose(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportCloseRecord>),
    #[cfg(feature = "codec-keep-alive")]
    CodecZenohTransportKeepAlive(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportKeepAliveRecord>),
    CodecZenohTransportFrameHeader(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportFrameHeaderRecord>),
    #[cfg(feature = "codec-fragment")]
    CodecZenohTransportFragmentHeader(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportFragmentHeaderRecord>),
    #[cfg(feature = "codec-join")]
    CodecZenohTransportJoin(::sce_forge_runtime::codec::Record<'r, 'f, TransportMessageCodecZenohTransportJoinRecord>),
}

// A record is a handle and its arm, whatever the arms' views hold, so handing
// one out costs the consumer two words of stack on every target.
const _: () = assert!(core::mem::size_of::<TransportMessageRecord<'static, 'static>>() <= 64);

/// The frames of `TransportMessage` laid one after the other in `&'f [u8]`,
/// read one record at a time through one reader (docs/adr/0130). The sequence
/// ends at the end of the bytes, at a tag no arm names (the start of something
/// else, which a single frame's default arm would take), and at the first
/// refusal, which is its verdict.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct TransportMessageRecords<'f>(::sce_forge_runtime::codec::Records<'f>);

#[allow(dead_code)]
impl<'f> TransportMessageRecords<'f> {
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
    pub fn next(&mut self) -> Option<TransportMessageRecord<'_, 'f>> {
        let _peek = self.0.head()?;
        match _peek & 0x1F {
            0u8 => Some(TransportMessageRecord::CodecZenohTransportOam(self.0.record())),
            #[cfg(feature = "codec-init-body")]
            1u8 => Some(TransportMessageRecord::CodecZenohTransportInit(self.0.record())),
            #[cfg(not(feature = "codec-init-body"))]
            1u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-open-body")]
            2u8 => Some(TransportMessageRecord::CodecZenohTransportOpen(self.0.record())),
            #[cfg(not(feature = "codec-open-body"))]
            2u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-close")]
            3u8 => Some(TransportMessageRecord::CodecZenohTransportClose(self.0.record())),
            #[cfg(not(feature = "codec-close"))]
            3u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-keep-alive")]
            4u8 => Some(TransportMessageRecord::CodecZenohTransportKeepAlive(self.0.record())),
            #[cfg(not(feature = "codec-keep-alive"))]
            4u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            5u8 => Some(TransportMessageRecord::CodecZenohTransportFrameHeader(self.0.record())),
            #[cfg(feature = "codec-fragment")]
            6u8 => Some(TransportMessageRecord::CodecZenohTransportFragmentHeader(self.0.record())),
            #[cfg(not(feature = "codec-fragment"))]
            6u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            #[cfg(feature = "codec-join")]
            7u8 => Some(TransportMessageRecord::CodecZenohTransportJoin(self.0.record())),
            #[cfg(not(feature = "codec-join"))]
            7u8 => {
                self.0.fail(CodecError::VariantArmNotBuilt);
                None
            }
            _ => None,
        }
    }
}

// ── Dispatch (ADR 0202) ──────────────────────────────────────────────
// A frame of `TransportMessage` read as the arm its tag names: that arm's view
// is read from where the frame starts and handed to the arm's method, so the
// stack under the read holds that arm's view and no other.

/// What a read of a frame of `TransportMessage` hands the arm its tag names to
/// (docs/adr/0202): one method per arm, handed the arm's view, read whole, and
/// the hook each chain entry of it was shown to. What the method answers is
/// what [`TransportMessageView::dispatch_with`] answers.
#[allow(dead_code)]
pub trait TransportMessageVisitor<'f, H = ()> {
    /// What each method answers.
    type Out;

    /// The frame is the arm `CodecZenohTransportOam`: its view, read whole.
    fn visit_codec_zenoh_transport_oam(&mut self, view: TransportOamView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohTransportInit`: its view, read whole.
    #[cfg(feature = "codec-init-body")]
    fn visit_codec_zenoh_transport_init(&mut self, view: TransportInitView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohTransportOpen`: its view, read whole.
    #[cfg(feature = "codec-open-body")]
    fn visit_codec_zenoh_transport_open(&mut self, view: TransportOpenView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohTransportClose`: its view, read whole.
    #[cfg(feature = "codec-close")]
    fn visit_codec_zenoh_transport_close(&mut self, view: TransportCloseView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohTransportKeepAlive`: its view, read whole.
    #[cfg(feature = "codec-keep-alive")]
    fn visit_codec_zenoh_transport_keep_alive(&mut self, view: TransportKeepAliveView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohTransportFrameHeader`: its view, read whole.
    fn visit_codec_zenoh_transport_frame_header(&mut self, view: TransportFrameHeaderView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohTransportFragmentHeader`: its view, read whole.
    #[cfg(feature = "codec-fragment")]
    fn visit_codec_zenoh_transport_fragment_header(&mut self, view: TransportFragmentHeaderView<'f>, hook: &mut H) -> Self::Out;

    /// The frame is the arm `CodecZenohTransportJoin`: its view, read whole.
    #[cfg(feature = "codec-join")]
    fn visit_codec_zenoh_transport_join(&mut self, view: TransportJoinView<'f>, hook: &mut H) -> Self::Out;

    /// The frame's tag, `tag`, is one no arm names: the view of the catch-all,
    /// read whole.
    fn other(&mut self, tag: TransportMessageUnknownTag, view: TransportOamView<'f>, hook: &mut H) -> Self::Out;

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
impl<'a> TransportMessageView<'a> {
    /// Read the frame at `cursor` as the arm its tag names and hand that arm's
    /// view to the arm's method of `visitor` (docs/adr/0202), every chain entry
    /// admitted: [`Self::dispatch_with`] with `()` as the hook.
    pub fn dispatch<'f, V: TransportMessageVisitor<'f>>(cursor: &mut SceCursor<'f>, visitor: &mut V) -> Result<V::Out, CodecError> {
        Self::dispatch_with(cursor, &mut (), visitor)
    }

    /// Read the frame at `cursor` as the arm its tag names, each chain entry
    /// shown to `hook` as it is read, and hand that arm's view and `hook` to
    /// the arm's method of `visitor` (docs/adr/0202): its answer is the answer.
    /// The cursor moves past the frame where the arm's view was read whole,
    /// as a decode moves it; a frame the arm's read refuses is answered with
    /// its refusal, no method is handed it, and the cursor stays where the
    /// frame starts.
    pub fn dispatch_with<'f, H: TransportMessageHook<'f>, V: TransportMessageVisitor<'f, H>>(cursor: &mut SceCursor<'f>, hook: &mut H, visitor: &mut V) -> Result<V::Out, CodecError> {
        let _peek = cursor.peek_u8()?;
        match _peek & 0x1F {
            0u8 => {
                let view = cursor.read_frame(|reader| TransportOamView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_oam(view, hook))
            }
            #[cfg(feature = "codec-init-body")]
            1u8 => {
                let view = cursor.read_frame(|reader| TransportInitView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_init(view, hook))
            }
            #[cfg(not(feature = "codec-init-body"))]
            1u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-open-body")]
            2u8 => {
                let view = cursor.read_frame(|reader| TransportOpenView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_open(view, hook))
            }
            #[cfg(not(feature = "codec-open-body"))]
            2u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-close")]
            3u8 => {
                let view = cursor.read_frame(|reader| TransportCloseView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_close(view, hook))
            }
            #[cfg(not(feature = "codec-close"))]
            3u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-keep-alive")]
            4u8 => {
                let view = cursor.read_frame(|reader| TransportKeepAliveView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_keep_alive(view, hook))
            }
            #[cfg(not(feature = "codec-keep-alive"))]
            4u8 => visitor.unbuilt(_peek),
            5u8 => {
                let view = cursor.read_frame(|reader| TransportFrameHeaderView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_frame_header(view, hook))
            }
            #[cfg(feature = "codec-fragment")]
            6u8 => {
                let view = cursor.read_frame(|reader| TransportFragmentHeaderView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_fragment_header(view, hook))
            }
            #[cfg(not(feature = "codec-fragment"))]
            6u8 => visitor.unbuilt(_peek),
            #[cfg(feature = "codec-join")]
            7u8 => {
                let view = cursor.read_frame(|reader| TransportJoinView::read_with(reader, hook))?;
                Ok(visitor.visit_codec_zenoh_transport_join(view, hook))
            }
            #[cfg(not(feature = "codec-join"))]
            7u8 => visitor.unbuilt(_peek),
            other => {
                let view = cursor.read_frame(|reader| TransportOamView::read_with(reader, hook))?;
                Ok(visitor.other(TransportMessageUnknownTag(other), view, hook))
            }
        }
    }
}

// ── Owned projection (storage-parameterised native form) ─────────────
// `TransportMessage<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `TransportMessageOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `TransportMessageOwned<Heap>` holds growable
// containers with the declared capacities advisory, `TransportMessageOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `TransportMessageOwned` alone is the build's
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
// `let v: TransportMessageOwned = TransportMessageOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> TransportMessageVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: TransportMessageLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: TransportMessageFrom<'a>>(self) -> Result<TransportMessageOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohTransportOam(_b) => TransportMessageOwnedVariant::CodecZenohTransportOam(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_b) => TransportMessageOwnedVariant::CodecZenohTransportInit(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_b) => TransportMessageOwnedVariant::CodecZenohTransportOpen(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_b) => TransportMessageOwnedVariant::CodecZenohTransportClose(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_b) => TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b.try_into_owned_in::<S>()?),
            Self::CodecZenohTransportFrameHeader(_b) => TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_b) => TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b.try_into_owned_in::<S>()?),
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_b) => TransportMessageOwnedVariant::CodecZenohTransportJoin(_b.try_into_owned_in::<S>()?),
            Self::Default { tag, body } => TransportMessageOwnedVariant::Default { tag, body: body.try_into_owned_in::<S>()? },
        })
    }
}

#[allow(dead_code)]
impl<S: TransportMessageStorage> TransportMessageOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn try_as_borrowed(&self) -> Result<TransportMessageVariantIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut TransportMessageVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
        match self {
            TransportMessageOwnedVariant::CodecZenohTransportOam(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportOam(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportOam(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-init-body")]
            TransportMessageOwnedVariant::CodecZenohTransportInit(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportInit(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportInit(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-open-body")]
            TransportMessageOwnedVariant::CodecZenohTransportOpen(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportOpen(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportOpen(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-close")]
            TransportMessageOwnedVariant::CodecZenohTransportClose(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportClose(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportClose(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-keep-alive")]
            TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportKeepAlive(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportKeepAlive(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportFrameHeader(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportFrameHeader(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-fragment")]
            TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportFragmentHeader(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportFragmentHeader(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            #[cfg(feature = "codec-join")]
            TransportMessageOwnedVariant::CodecZenohTransportJoin(_b) => {
                *_out = TransportMessageVariantIn::CodecZenohTransportJoin(Default::default());
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::CodecZenohTransportJoin(_o) = _out {
                    _b.try_as_borrowed_into(_o)?;
                }
            }
            TransportMessageOwnedVariant::Default { tag, body } => {
                *_out = TransportMessageVariantIn::Default { tag: *tag, body: Default::default() };
                #[allow(irrefutable_let_patterns)]
                if let TransportMessageVariantIn::Default { body: _o, .. } = _out {
                    body.try_as_borrowed_into(_o)?;
                }
            }
        }
        Ok(())
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `TransportMessage<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> TransportMessageIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: TransportMessageLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`TransportMessageOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: TransportMessageFrom<'a>>(self) -> Result<TransportMessageOwned<S>, CodecError> {
        Ok(TransportMessageOwned {
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    // No projection at the build's default profile: on the heap-free tier
    // that is `Inline`, which holds no field whose protocol states no bound
    // (docs/adr/0077 §7). Name the profile, `try_into_owned_in::<S>()`.
}

#[allow(dead_code)]
impl<S: TransportMessageStorage> TransportMessageOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `try_as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    /// Fallible: a bounded `<sce:repeat>` / `<sce:tlv-chain>` list holding
    /// more than its declared `N` raises `CodecError::TooManyElements` — the
    /// same bound decode enforces. Only a growable profile can hold such a
    /// list; on the inline profile the source is already within bounds.
    pub fn try_as_borrowed(&self) -> Result<TransportMessageIn<::sce_forge_runtime::codec::Lent<'_, S>>, CodecError> {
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
    pub fn try_as_borrowed_into<'o>(&'o self, _out: &mut TransportMessageIn<::sce_forge_runtime::codec::Lent<'o, S>>) -> Result<(), CodecError> {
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
    pub fn transcode_in<D: for<'x> TransportMessageFrom<'x>>(&self) -> Result<TransportMessageOwned<D>, CodecError> {
        self.try_as_borrowed()?.try_into_owned_in::<D>()
    }
}

#[cfg(feature = "codec-init-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Origin: super::transport_init::TransportInitOrigin {}

#[cfg(feature = "codec-init-body")]
impl<S: super::transport_init::TransportInitOrigin> TransportMessageGatedChild1Origin for S {}

#[cfg(not(feature = "codec-init-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild1Origin {}

#[cfg(not(feature = "codec-init-body"))]
impl<S> TransportMessageGatedChild1Origin for S {}

#[cfg(feature = "codec-open-body")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Origin: super::transport_open::TransportOpenOrigin {}

#[cfg(feature = "codec-open-body")]
impl<S: super::transport_open::TransportOpenOrigin> TransportMessageGatedChild2Origin for S {}

#[cfg(not(feature = "codec-open-body"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild2Origin {}

#[cfg(not(feature = "codec-open-body"))]
impl<S> TransportMessageGatedChild2Origin for S {}

#[cfg(feature = "codec-close")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Origin: super::transport_close::TransportCloseOrigin {}

#[cfg(feature = "codec-close")]
impl<S: super::transport_close::TransportCloseOrigin> TransportMessageGatedChild3Origin for S {}

#[cfg(not(feature = "codec-close"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild3Origin {}

#[cfg(not(feature = "codec-close"))]
impl<S> TransportMessageGatedChild3Origin for S {}

#[cfg(feature = "codec-keep-alive")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Origin: super::transport_keep_alive::TransportKeepAliveOrigin {}

#[cfg(feature = "codec-keep-alive")]
impl<S: super::transport_keep_alive::TransportKeepAliveOrigin> TransportMessageGatedChild4Origin for S {}

#[cfg(not(feature = "codec-keep-alive"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild4Origin {}

#[cfg(not(feature = "codec-keep-alive"))]
impl<S> TransportMessageGatedChild4Origin for S {}

#[cfg(feature = "codec-fragment")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Origin: super::transport_fragment_header::TransportFragmentHeaderOrigin {}

#[cfg(feature = "codec-fragment")]
impl<S: super::transport_fragment_header::TransportFragmentHeaderOrigin> TransportMessageGatedChild6Origin for S {}

#[cfg(not(feature = "codec-fragment"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild6Origin {}

#[cfg(not(feature = "codec-fragment"))]
impl<S> TransportMessageGatedChild6Origin for S {}

#[cfg(feature = "codec-join")]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Origin: super::transport_join::TransportJoinOrigin {}

#[cfg(feature = "codec-join")]
impl<S: super::transport_join::TransportJoinOrigin> TransportMessageGatedChild7Origin for S {}

#[cfg(not(feature = "codec-join"))]
#[allow(dead_code)]
pub trait TransportMessageGatedChild7Origin {}

#[cfg(not(feature = "codec-join"))]
impl<S> TransportMessageGatedChild7Origin for S {}

/// What the origin projection of `TransportMessage` asks of a storage profile
/// beside TransportMessageStorage: that it is an origin profile, and
/// that each byte string and text of `TransportMessage` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait TransportMessageOrigin: TransportMessageStorage + ::sce_forge_runtime::codec::OriginStorage + super::transport_oam::TransportOamOrigin + TransportMessageGatedChild1Origin + TransportMessageGatedChild2Origin + TransportMessageGatedChild3Origin + TransportMessageGatedChild4Origin + super::transport_frame_header::TransportFrameHeaderOrigin + TransportMessageGatedChild6Origin + TransportMessageGatedChild7Origin {}

impl<S: TransportMessageStorage + ::sce_forge_runtime::codec::OriginStorage + super::transport_oam::TransportOamOrigin + TransportMessageGatedChild1Origin + TransportMessageGatedChild2Origin + TransportMessageGatedChild3Origin + TransportMessageGatedChild4Origin + super::transport_frame_header::TransportFrameHeaderOrigin + TransportMessageGatedChild6Origin + TransportMessageGatedChild7Origin> TransportMessageOrigin for S {}

#[allow(dead_code)]
impl<'a, D> TransportMessageVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: TransportMessageLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: TransportMessageOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<TransportMessageOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohTransportOam(_b) => TransportMessageOwnedVariant::CodecZenohTransportOam(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-init-body")]
            Self::CodecZenohTransportInit(_b) => TransportMessageOwnedVariant::CodecZenohTransportInit(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-open-body")]
            Self::CodecZenohTransportOpen(_b) => TransportMessageOwnedVariant::CodecZenohTransportOpen(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-close")]
            Self::CodecZenohTransportClose(_b) => TransportMessageOwnedVariant::CodecZenohTransportClose(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-keep-alive")]
            Self::CodecZenohTransportKeepAlive(_b) => TransportMessageOwnedVariant::CodecZenohTransportKeepAlive(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::CodecZenohTransportFrameHeader(_b) => TransportMessageOwnedVariant::CodecZenohTransportFrameHeader(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-fragment")]
            Self::CodecZenohTransportFragmentHeader(_b) => TransportMessageOwnedVariant::CodecZenohTransportFragmentHeader(_b.try_into_owned_in_origin::<S>(origin)?),
            #[cfg(feature = "codec-join")]
            Self::CodecZenohTransportJoin(_b) => TransportMessageOwnedVariant::CodecZenohTransportJoin(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default { tag, body } => TransportMessageOwnedVariant::Default { tag, body: body.try_into_owned_in_origin::<S>(origin)? },
        })
    }
}

#[allow(dead_code)]
impl<'a, D> TransportMessageIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: TransportMessageLentStorage {
    /// Project this borrowed view into an owned [`TransportMessageOwned`]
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
    pub fn try_into_owned_in_origin<S: TransportMessageOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<TransportMessageOwned<S>, CodecError> {
        Ok(TransportMessageOwned {
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}