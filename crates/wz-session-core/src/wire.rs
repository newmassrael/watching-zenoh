// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The owned wire types of the data plane, spelled at
//! [`WireStorage`](crate::network_message::WireStorage).
//!
//! # Why a module of aliases
//!
//! The generated owned types are generic over a storage profile and default to
//! the SCE one: `PushOwned` is `PushOwned<DefaultStorage>`. The messages a
//! receive path hands up are not the default any more on an AP build (they are
//! [`RxShared`](crate::rx_profile::RxShared), whose byte fields are ranges of the
//! frame), so a function that takes "a received Push" has to name that profile or
//! it silently names the wrong type. Naming it at every site would put a generic
//! argument on a few hundred lines; naming it once, here, under the short names
//! the sites already use, puts one `use` line on each file and nothing else.
//!
//! The aliases are for code that holds a RECEIVED message, or builds one that a
//! receive path will hold (a builder whose output is encoded and also dispatched
//! to a local subscriber, a test fixture handed to a registry). Code that works
//! on any profile is generic over the codec's own storage bound instead
//! (`S: wz_codecs::push::PushStorage`) and takes the generated types directly;
//! the two do not mix on one function.
//!
//! # What is not here
//!
//! Types the control plane owns stay on the default: a `Declare`'s key
//! expression, an `Init`'s extensions, an `Oam` body. A type that both planes
//! carry (`WireexprOwned`, `ExtEntryOwned`) is NOT aliased here for a reason a
//! reader would otherwise rediscover: a helper that took the alias would accept
//! one plane's value and refuse the other's. Those helpers are generic.

use sce_forge_runtime::codec::{Bounded, CodecError, SceByteBuf, SceStr};

pub use crate::network_message::WireStorage;

/// Copy `b` into a byte field of a wire-profile message. The same copy as
/// [`codec_owned::owned_bytes`](crate::codec_owned::owned_bytes), named for the
/// data plane's builders: the field's container and bounds are inferred from
/// the field of the [`PushOwned`] (or Request, Response) the result is assigned
/// to. `LengthOutOfRange` past the field's bound, `CapacityExceeded` past what
/// the profile stores.
///
/// A COPY on every profile: a builder's bytes are not part of any frame, so
/// there is nothing here to share.
pub fn wire_bytes<B: SceByteBuf, const MAX: usize, const MIN: usize>(
    b: &[u8],
) -> Result<Bounded<B, MAX, MIN>, CodecError> {
    Bounded::from_slice(b)
}

/// Copy `s` into a text field of a wire-profile message; see [`wire_bytes`].
pub fn wire_string<T: SceStr, const MAX: usize, const MIN: usize>(
    s: &str,
) -> Result<Bounded<T, MAX, MIN>, CodecError> {
    Bounded::from_text(s)
}

/// A received (or about-to-be-dispatched) `Push`.
#[cfg(feature = "codec-push")]
pub type PushOwned = wz_codecs::push::PushOwned<WireStorage>;
/// The body of a [`PushOwned`].
#[cfg(feature = "codec-push")]
pub type PushOwnedVariant = wz_codecs::push::PushOwnedVariant<WireStorage>;

/// The owned form of a Push read as its view where its frame lies: what a receive path that lent
/// the record hands to a reader of the owned message. The view is first filled into the codec's
/// record at the wire profile's capacity, whose lists grow, so a chain of any length is kept, and
/// that record is projected into the owned one.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn push_of_view<'f>(view: &wz_codecs::push::PushView<'f>) -> Result<PushOwned, CodecError> {
    let mut record =
        wz_codecs::push::PushIn::<sce_forge_runtime::codec::Lent<'f, WireStorage>>::default();
    view.into_builder(&mut record)?;
    record.try_into_owned_in::<WireStorage>()
}

/// A received `Request`.
#[cfg(feature = "codec-request")]
pub type RequestOwned = wz_codecs::request::RequestOwned<WireStorage>;

/// The owned form of a Request read as its view where its frame lies, made as
/// [`push_of_view`] makes a Push's.
#[cfg(all(feature = "alloc", feature = "codec-request"))]
pub fn request_of_view<'f>(
    view: &wz_codecs::request::RequestView<'f>,
) -> Result<RequestOwned, CodecError> {
    let mut record =
        wz_codecs::request::RequestIn::<sce_forge_runtime::codec::Lent<'f, WireStorage>>::default();
    view.into_builder(&mut record)?;
    record.try_into_owned_in::<WireStorage>()
}
/// The body of a [`RequestOwned`].
#[cfg(feature = "codec-request")]
pub type RequestOwnedVariant = wz_codecs::request::RequestOwnedVariant<WireStorage>;

/// A received `Response`.
#[cfg(feature = "codec-response")]
pub type ResponseOwned = wz_codecs::response::ResponseOwned<WireStorage>;

/// The owned form of a Response read as its view where its frame lies, made as
/// [`push_of_view`] makes a Push's.
#[cfg(all(feature = "alloc", feature = "codec-response"))]
pub fn response_of_view<'f>(
    view: &wz_codecs::response::ResponseView<'f>,
) -> Result<ResponseOwned, CodecError> {
    let mut record = wz_codecs::response::ResponseIn::<
        sce_forge_runtime::codec::Lent<'f, WireStorage>,
    >::default();
    view.into_builder(&mut record)?;
    record.try_into_owned_in::<WireStorage>()
}
/// The body of a [`ResponseOwned`].
#[cfg(feature = "codec-response")]
pub type ResponseOwnedVariant = wz_codecs::response::ResponseOwnedVariant<WireStorage>;

/// The parts a wire-plane message is built from, at [`WireStorage`].
///
/// For the BUILDERS of `Push`, `Request` and `Response` messages
/// (`push_build`, `request_build`, `response_build`), which assemble every
/// part of a message at the wire profile and name each part's type to do it. A
/// reader that works on a part from either plane does not import these: it is
/// generic over the profile (`S: WireexprStorage`, the part's own bound), as
/// `wireexpr_resolve` and `attachment` are. The split is the one the module doc above draws, drawn
/// again at the leaves.
pub mod parts {
    use super::WireStorage;

    /// An extension entry of a wire-plane message's chain.
    pub type ExtEntryOwned = wz_codecs::ext_entry::ExtEntryOwned<WireStorage>;
    /// The body variant of an [`ExtEntryOwned`].
    pub type ExtEntryOwnedVariant = wz_codecs::ext_entry::ExtEntryOwnedVariant<WireStorage>;
    /// An `ExtZbuf` body.
    pub type ExtZbufOwned = wz_codecs::ext_zbuf::ExtZbufOwned<WireStorage>;
    /// A key expression.
    pub type WireexprOwned = wz_codecs::wireexpr::WireexprOwned<WireStorage>;
    /// The mapping arm of a [`WireexprOwned`].
    pub type WireexprOwnedVariant = wz_codecs::wireexpr::WireexprOwnedVariant<WireStorage>;
    /// The sender-mapped arm.
    pub type WireexprLocalOwned = wz_codecs::wireexpr_local::WireexprLocalOwned<WireStorage>;
    /// The receiver-mapped arm.
    pub type WireexprNonlocalOwned =
        wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned<WireStorage>;
    /// A Put body.
    pub type MsgPutOwned = wz_codecs::msg_put::MsgPutOwned<WireStorage>;
    /// A Del body.
    pub type MsgDelOwned = wz_codecs::msg_del::MsgDelOwned<WireStorage>;
    /// A timestamp.
    pub type TimestampOwned = wz_codecs::timestamp::TimestampOwned<WireStorage>;
    /// An encoding.
    pub type EncodingOwned = wz_codecs::encoding::EncodingOwned<WireStorage>;
    /// A Query body.
    #[cfg(feature = "codec-request")]
    pub type QueryOwned = wz_codecs::query::QueryOwned<WireStorage>;
    /// An extension entry of a Query's chain, which has an entry of its own
    /// (R3044): its ZBuf arm reads the shape a shared-memory marker before it
    /// selects.
    #[cfg(feature = "codec-request")]
    pub type QueryExtEntryOwned = wz_codecs::query_ext_entry::QueryExtEntryOwned<WireStorage>;
    /// The body variant of a [`QueryExtEntryOwned`].
    #[cfg(feature = "codec-request")]
    pub type QueryExtEntryOwnedVariant =
        wz_codecs::query_ext_entry::QueryExtEntryOwnedVariant<WireStorage>;
    /// A Reply body.
    #[cfg(feature = "codec-response")]
    pub type ReplyOwned = wz_codecs::reply::ReplyOwned<WireStorage>;
    /// The body variant of a [`ReplyOwned`].
    #[cfg(feature = "codec-response")]
    pub type ReplyOwnedVariant = wz_codecs::reply::ReplyOwnedVariant<WireStorage>;
    /// An Err body.
    #[cfg(feature = "codec-response")]
    pub type ErrOwned = wz_codecs::err::ErrOwned<WireStorage>;
}
