// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The receive-side storage profile: a decoded message whose byte fields are
//! ranges of the frame it was decoded from.
//!
//! # What this is for
//!
//! A received frame is an [`RxBytes`], and since R2971 it can be a range of the
//! storage the link read into (a recycled buffer, a slot of the node's receive
//! pool, a datagram quinn already refcounts) rather than a copy of it. The
//! decode that follows used to undo that: `try_into_owned` builds every byte
//! field of the owned message from a borrowed slice alone, so the payload was
//! copied out of the frame it sat in, and the sample a subscriber was handed was
//! copied again. SCE's origin seam (`generate --owned-origin`,
//! `OriginStorage`) is the missing place to say where a slice came from, and
//! this module is the profile that uses it: `RxShared` builds each byte field
//! as a second reference to the frame, so the payload of a received `Put` is
//! the frame's own bytes for as long as anything holds it.
//!
//! Upstream's receiver does the same thing and calls it a `ZSlice`: an `Arc` on
//! the storage plus a range (`commons/zenoh-buffers/src/zslice.rs` @
//! `pub struct ZSlice {`). [`RxBytes`] is that type here and
//! [`RxSharedBytes`] is the byte container of
//! the owned message, one field wide.
//!
//! # What is shared and what is not
//!
//! The profile chooses a container per byte field, by the field's tag, from
//! the lists given to `rx_holders!` below. A payload, and the identifiers and
//! cookies beside it, are shared: a range of the frame costs no allocation, and
//! the payload is what a subscriber is handed. An encoding's schema is COPIED: it
//! is at most 255 bytes of metadata, sharing it saves nothing, and the shared
//! container is 24 bytes larger than the heap one, which a router pays again
//! for every face it forwards a message to. Copied, the schema costs what it
//! cost when it was text.
//!
//! TEXT fields are not shared either: a key expression suffix is a few dozen
//! bytes, a `String` here is the heap container the rest of the workspace
//! already uses for it, and sharing a range of a frame as a `str` would add an
//! unchecked-UTF-8 container for a saving nobody can measure. A text field is
//! copied, which is `HeapStr`'s own `from_view`.
//!
//! # What a slice that is not part of the frame does
//!
//! A borrowed view can be built by hand: a default field is the empty slice, a
//! test passes a literal, a builder encodes a message and decodes it back from a
//! buffer of its own. The container's
//! [`FromOrigin`] is told to decide, so
//! [`RxSharedBytes`] COPIES such a slice. The
//! alternative, refusing it, would turn a message assembled outside a frame
//! into a decode error for no reason the sender could act on; copying is what
//! every byte field cost before.
//!
//! # What this module does NOT do
//!
//! An owned value does not remember its origin, so moving a message between
//! profiles (`transcode_in`) still copies; decode straight into this profile.
//! And it is AP-only: `Arc` needs pointer-width atomics, which ARMv6-M does not
//! have, so the MCU profiles keep the owned form and this module does not exist
//! for them (`rx-shared-bytes`).

use alloc::vec::Vec;

use sce_forge_runtime::codec::{
    copy_from_origin, copy_str_from_origin, subrange_of, CodecError, Copying, Fewest, FromOrigin,
    FromOriginStr, GrowBytes, GrowStr, HoldsBytes, HoldsList, HoldsStr, OriginStorage, SceByteBuf,
};

use crate::link::RxBytes;

/// The storage profile whose byte fields are ranges of the frame they were
/// decoded from. Use it with `try_into_owned_in_origin::<RxShared>(&frame)`.
///
/// A zero-sized marker, as [`Heap`](sce_forge_runtime::codec::Heap) is: the
/// profile is a choice of types, and the data lives in the containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RxShared;

/// A byte field of a message decoded into [`RxShared`]: a range of the frame,
/// or a copy when the bytes did not come from one.
///
/// It grows to whatever the field's bound admits, as the heap container does,
/// so one type serves every byte field the profile shares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RxSharedBytes(RxBytes);

impl RxSharedBytes {
    /// The field as a frame-sized handle: cloning it shares the storage, and
    /// handing it up to a subscriber is how a sample comes to hold the frame.
    pub fn as_rx_bytes(&self) -> &RxBytes {
        &self.0
    }

    /// The field as a frame-sized handle, by value.
    pub fn into_rx_bytes(self) -> RxBytes {
        self.0
    }

    /// Whether the field is a range of lent storage (sharing the frame) rather
    /// than owned bytes.
    pub fn is_shared(&self) -> bool {
        self.0.is_shared()
    }

    /// The field's bytes.
    pub fn as_slice(&self) -> &[u8] {
        self.0.as_slice()
    }
}

impl SceByteBuf for RxSharedBytes {
    /// A copy: this is the constructor a field built WITHOUT a frame uses (a
    /// builder's payload, a default), and a slice with no origin has nothing to
    /// share.
    fn from_slice(b: &[u8]) -> Result<Self, CodecError> {
        Ok(Self(RxBytes::from(Vec::from(b))))
    }

    fn as_slice(&self) -> &[u8] {
        self.0.as_slice()
    }
}

impl Fewest for RxSharedBytes {
    /// `MIN` zero bytes, owned: a default field has no frame to share.
    fn fewest<const MIN: usize>() -> Self {
        Self(RxBytes::from(alloc::vec![0u8; MIN]))
    }
}

impl core::ops::Deref for RxSharedBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

impl PartialEq<&[u8]> for RxSharedBytes {
    fn eq(&self, other: &&[u8]) -> bool {
        self.0.as_slice() == *other
    }
}

impl<const M: usize> PartialEq<&[u8; M]> for RxSharedBytes {
    fn eq(&self, other: &&[u8; M]) -> bool {
        self.0.as_slice() == other.as_slice()
    }
}

// The tag is unused: every list and text field of this profile grows, as on the
// heap; only the byte fields' containers differ from the heap's.
impl<Tag> HoldsList<Tag> for RxShared {
    type List<T>
        = Vec<T>
    where
        T: Default + core::fmt::Debug + Clone + PartialEq;
}

impl<Tag> HoldsStr<Tag> for RxShared {
    type Str = GrowStr;
}

/// Holds each listed byte tag of [`RxShared`] in `$holder`.
///
/// A list per container rather than one impl for every tag, so that a field
/// can be copied where sharing the frame costs more than it saves. A byte tag
/// on no list has no container here, and the bound the generated origin
/// projection asks of the profile for it (`OriginBytes<Tag>`) does not hold: a
/// codec that gains a byte field does not decode into this profile until the
/// field is given a holder. A tag carries the `cfg` of the feature that builds
/// its codec, as its module exists only then.
macro_rules! rx_holders {
    ($holder:ty => $( $(#[$attr:meta])* $tag:path ),+ $(,)?) => {
        $(
            $(#[$attr])*
            impl HoldsBytes<$tag> for RxShared {
                type Bytes = $holder;
            }
        )+
    };
}

// Shared, a range of the frame: the payloads, and the identifiers and cookies
// beside them.
rx_holders!(RxSharedBytes =>
    wz_codecs::compressed_batch::CompressedBatchPayloadField,
    #[cfg(feature = "codec-response")]
    wz_codecs::err::ErrPayloadField,
    wz_codecs::ext_zbuf::ExtZbufValueField,
    #[cfg(feature = "codec-fragment")]
    wz_codecs::fragment::FragmentPayloadField,
    #[cfg(feature = "codec-frame")]
    wz_codecs::frame::FramePayloadField,
    #[cfg(feature = "codec-hello")]
    wz_codecs::hello::HelloZidField,
    #[cfg(feature = "codec-init-body")]
    wz_codecs::init_body::InitBodyCookieField,
    #[cfg(feature = "codec-init-body")]
    wz_codecs::init_body::InitBodyZidField,
    #[cfg(feature = "codec-join")]
    wz_codecs::join::JoinZidField,
    #[cfg(feature = "codec-linkstate")]
    wz_codecs::linkstate::LinkstateZidField,
    wz_codecs::msg_put::MsgPutPayloadField,
    #[cfg(feature = "codec-open-body")]
    wz_codecs::open_body::OpenBodyCookieField,
    #[cfg(feature = "request-query")]
    wz_codecs::query::QueryParametersField,
    #[cfg(feature = "request-query")]
    wz_codecs::query_value::QueryValuePayloadField,
    // The body of a Request a build without `request-query` reads past, held as the frame's.
    #[cfg(feature = "codec-request")]
    wz_codecs::request::RequestCrossedArmField,
    #[cfg(feature = "codec-scout")]
    wz_codecs::scout::ScoutZidField,
    #[cfg(feature = "transport-link-serial")]
    wz_codecs::serial_envelope::SerialEnvelopePayloadField,
    wz_codecs::stream_envelope::StreamEnvelopePayloadField,
    wz_codecs::timestamp::TimestampZidField,
    wz_codecs::zbuf_slice::ZbufSliceBytesField,
);

// Copied: at most 255 bytes of metadata, held as the text it replaced was.
rx_holders!(GrowBytes => wz_codecs::encoding::EncodingSchemaField);

/// A decode that is not handed the frame (`decode`, `try_into_owned_in`) copies
/// each byte field out of it, as the heap does; only the origin projection
/// below shares.
impl Copying for RxShared {}

impl OriginStorage for RxShared {
    type Origin = RxBytes;
}

/// The shared container: a range of the frame when `view` is part of it, and a
/// copy of `view` when it is not (see the module doc).
impl FromOrigin<RxBytes> for RxSharedBytes {
    fn from_origin(origin: &RxBytes, view: &[u8]) -> Result<Self, CodecError> {
        // An empty view first. `subrange_of` compares addresses, and the empty
        // slice a default field holds has a dangling one that can happen to
        // equal a position in the frame; an empty field shares nothing worth
        // naming, and an owned empty vector is the honest answer.
        if view.is_empty() {
            return Ok(Self(RxBytes::from(Vec::new())));
        }
        match subrange_of(origin.as_slice(), view).and_then(|range| origin.subslice(range)) {
            Some(shared) => Ok(Self(shared)),
            None => <Self as SceByteBuf>::from_slice(view),
        }
    }
}

/// The copying container of a byte field this profile does not share.
impl FromOrigin<RxBytes> for GrowBytes {
    fn from_origin(origin: &RxBytes, view: &[u8]) -> Result<Self, CodecError> {
        copy_from_origin(origin, view)
    }
}

/// Every text field of this profile is a copy.
impl FromOriginStr<RxBytes> for GrowStr {
    fn from_origin_str(origin: &RxBytes, view: &str) -> Result<Self, CodecError> {
        copy_str_from_origin(origin, view)
    }
}

#[cfg(all(test, feature = "codec-push"))]
mod tests {
    use super::*;
    use crate::put_payload::inline_bytes;
    use alloc::sync::Arc;
    use alloc::vec;
    use core::any::TypeId;
    use core::mem::size_of;
    use sce_forge_runtime::codec::{Heap, Lent, OriginBytes, SceCursor};
    use wz_codecs::encoding::{EncodingIn, EncodingOwned, EncodingSchemaField};
    use wz_codecs::lent::Push;
    use wz_codecs::msg_put::{MsgPutExtensionsHas0x12, MsgPutPayloadField};
    use wz_codecs::node::Node;
    use wz_codecs::push::{PushOwned, PushOwnedVariant, PushStorage};

    use crate::link::RxStorage;

    /// The size of a received `PushOwned` with the encoding's schema held as
    /// text, as the AP host build measures it. The router clones one per face
    /// it forwards to, so the schema's container must not move it. Measured on
    /// x86_64 at SCE 1706d1499b7. Each field a Push may leave out is the table
    /// runtime's `Maybe`, whose flag is a byte of its own where an `Option`
    /// takes its value's niche (SCE ADR 0180, D2), so the Push and the Put
    /// inside it hold one word more for each such field than an `Option` would.
    ///
    /// The message is mostly words (its containers' pointers and lengths), so
    /// the size is the host's: 180 B measured on 32-bit x86 Linux (Layer
    /// C1p32). A host of another layout has no row, and the two relative
    /// assertions of the test below are what hold the schema there.
    #[cfg(target_pointer_width = "64")]
    const PUSH_OWNED_BYTES_AT_TEXT_SCHEMA: usize = 352;
    #[cfg(all(target_arch = "x86", target_os = "linux"))]
    const PUSH_OWNED_BYTES_AT_TEXT_SCHEMA: usize = 180;

    /// The wire of a literal Push carrying `payload`, laid in a larger storage
    /// at a non-zero offset so a range that were mistaken for the whole storage
    /// would show.
    fn framed(payload: &[u8]) -> (Arc<dyn RxStorage>, RxBytes, core::ops::Range<usize>) {
        let push = crate::push_build::build_push_literal("demo/rx", payload).expect("a push");
        laid(&push.encode_to_vec())
    }

    /// `wire` laid in a larger storage at a non-zero offset, and the frame that
    /// is its range of that storage.
    fn laid(wire: &[u8]) -> (Arc<dyn RxStorage>, RxBytes, core::ops::Range<usize>) {
        let mut storage = vec![0xEEu8; 7];
        let start = storage.len();
        storage.extend_from_slice(wire);
        let end = storage.len();
        storage.extend_from_slice(&[0xDD; 5]);
        let storage: Arc<dyn RxStorage> = Arc::new(storage);
        let frame = RxBytes::shared(storage.clone(), start..end).expect("the wire is in storage");
        (storage, frame, start..end)
    }

    fn payload_of<S: PushStorage>(push: &PushOwned<S>) -> &[u8] {
        match &push.body {
            PushOwnedVariant::CodecZenohMsgPut(put) => {
                inline_bytes(put).expect("an inline Put carries a payload")
            }
            other => panic!("expected a Put body, got {other:?}"),
        }
    }

    /// THE WITNESS. The payload of a Push decoded into [`RxShared`] is the frame's
    /// own bytes -- the same addresses, a reference on the same storage -- and
    /// the storage goes home only when the last of them drops.
    #[test]
    fn a_payload_decoded_in_origin_is_a_range_of_the_frame() {
        let payload = b"zero-copy payload, long enough to be unmistakable";
        let (storage, frame, range) = framed(payload);
        let base = Arc::strong_count(&storage);

        let borrowed =
            Push::decode(&mut SceCursor::new(frame.as_slice())).expect("the frame decodes");
        let owned = borrowed
            .try_into_owned_in_origin::<RxShared>(&frame)
            .expect("the projection succeeds");

        let got = payload_of(&owned);
        assert_eq!(got, payload, "the bytes are the payload");
        let frame_start = frame.as_slice().as_ptr() as usize;
        let at = got.as_ptr() as usize;
        assert!(
            at >= frame_start && at + got.len() <= frame_start + (range.end - range.start),
            "the payload lies INSIDE the frame's own bytes, not beside them"
        );
        assert_eq!(
            Arc::strong_count(&storage),
            base + 1,
            "the payload holds a second reference to the frame's storage"
        );

        drop(owned);
        assert_eq!(
            Arc::strong_count(&storage),
            base,
            "the reference goes home with the message"
        );
    }

    /// THE CONTROL, on the same bytes through the copying projection. The two
    /// agree on what the payload IS and disagree on where it LIVES, which is the
    /// whole of the difference; without this leg the witness above would pass for
    /// any profile that happened to keep an address near the frame.
    #[test]
    fn the_copying_projection_does_not_share_the_frame() {
        let payload = b"zero-copy payload, long enough to be unmistakable";
        let (storage, frame, range) = framed(payload);
        let base = Arc::strong_count(&storage);

        let borrowed =
            Push::decode(&mut SceCursor::new(frame.as_slice())).expect("the frame decodes");
        let owned = borrowed
            .try_into_owned_in::<Heap>()
            .expect("the copying projection succeeds");

        let got = payload_of(&owned);
        assert_eq!(got, payload);
        let frame_start = frame.as_slice().as_ptr() as usize;
        let at = got.as_ptr() as usize;
        assert!(
            at < frame_start || at >= frame_start + (range.end - range.start),
            "a copy lives outside the frame"
        );
        assert_eq!(Arc::strong_count(&storage), base, "and holds no reference");
    }

    /// A view that is not part of the origin is copied, not refused, and the
    /// result is the same bytes -- the case of a message assembled by hand.
    #[test]
    fn a_slice_that_is_not_part_of_the_frame_is_copied() {
        let (storage, frame, _) = framed(b"in the frame");
        let base = Arc::strong_count(&storage);

        let elsewhere = b"not in the frame at all";
        let field: RxSharedBytes =
            <RxShared as OriginBytes<MsgPutPayloadField>>::bytes_from(&frame, elsewhere)
                .expect("a foreign view is accepted");

        assert_eq!(field.as_slice(), elsewhere);
        assert!(!field.is_shared(), "it is owned bytes, not a range");
        assert_eq!(Arc::strong_count(&storage), base, "and holds no reference");
    }

    /// An empty view is an owned empty field whatever its address, which can
    /// equal a position inside the frame.
    #[test]
    fn an_empty_view_shares_nothing() {
        let (storage, frame, _) = framed(b"x");
        let base = Arc::strong_count(&storage);
        let inside_the_frame = &frame.as_slice()[3..3];

        let field: RxSharedBytes =
            <RxShared as OriginBytes<MsgPutPayloadField>>::bytes_from(&frame, inside_the_frame)
                .expect("empty is accepted");

        assert!(field.as_slice().is_empty());
        assert!(!field.is_shared());
        assert_eq!(Arc::strong_count(&storage), base);
    }

    /// The schema is held in the copying container and the payload in the
    /// shared one, told apart by type, not by size.
    #[test]
    fn each_byte_field_is_held_in_the_container_its_list_names() {
        assert_eq!(
            TypeId::of::<<RxShared as HoldsBytes<EncodingSchemaField>>::Bytes>(),
            TypeId::of::<GrowBytes>(),
            "the schema is copied"
        );
        assert_eq!(
            TypeId::of::<<RxShared as HoldsBytes<MsgPutPayloadField>>::Bytes>(),
            TypeId::of::<RxSharedBytes>(),
            "the payload is shared"
        );
    }

    /// The schema's container is the size of the text container it replaced,
    /// so an encoding, and a Push that carries one, cost what they did then.
    #[test]
    fn the_schema_costs_what_its_text_cost() {
        assert_eq!(
            size_of::<<RxShared as HoldsBytes<EncodingSchemaField>>::Bytes>(),
            size_of::<GrowStr>()
        );
        assert_eq!(
            size_of::<EncodingOwned<RxShared>>(),
            size_of::<EncodingOwned<Heap>>()
        );
        #[cfg(any(
            target_pointer_width = "64",
            all(target_arch = "x86", target_os = "linux")
        ))]
        assert_eq!(
            size_of::<PushOwned<RxShared>>(),
            PUSH_OWNED_BYTES_AT_TEXT_SCHEMA
        );
    }

    /// A schema decoded in origin is a copy of the frame's bytes and holds no
    /// reference to the frame, where a payload beside it would share it.
    #[test]
    fn a_schema_decoded_in_origin_is_a_copy() {
        // Encoding: id 0 with a schema (bit 0), the schema's length 3, "abc".
        let (storage, frame, _) = laid(&[0x01, 0x03, b'a', b'b', b'c']);
        let base = Arc::strong_count(&storage);

        let borrowed = EncodingIn::<Lent<'_, Node>>::decode(&mut SceCursor::new(frame.as_slice()))
            .expect("the encoding decodes");
        let owned = borrowed
            .try_into_owned_in_origin::<RxShared>(&frame)
            .expect("the projection succeeds");

        let schema = owned
            .schema
            .as_option()
            .expect("the encoding carries a schema")
            .as_bytes()
            .into_inner()
            .as_slice();
        assert_eq!(schema, b"abc");
        assert_eq!(
            subrange_of(frame.as_slice(), schema),
            None,
            "the schema lives outside the frame"
        );
        assert_eq!(
            Arc::strong_count(&storage),
            base,
            "and holds no reference to it"
        );
    }

    /// The copying container copies a view that IS part of the frame, which
    /// the shared one would have shared.
    #[test]
    fn the_copying_container_copies_a_view_of_the_frame() {
        let (storage, frame, _) = framed(b"in the frame");
        let base = Arc::strong_count(&storage);
        let inside = &frame.as_slice()[1..4];

        let copied: GrowBytes =
            <RxShared as OriginBytes<EncodingSchemaField>>::bytes_from(&frame, inside)
                .expect("a view of the frame is accepted");
        assert_eq!(copied.as_slice(), inside);
        assert_eq!(subrange_of(frame.as_slice(), copied.as_slice()), None);
        assert_eq!(Arc::strong_count(&storage), base);

        let shared: RxSharedBytes =
            <RxShared as OriginBytes<MsgPutPayloadField>>::bytes_from(&frame, inside)
                .expect("a view of the frame is accepted");
        assert!(shared.is_shared(), "the control: the same view, shared");
        assert_eq!(Arc::strong_count(&storage), base + 1);
    }

    /// An OWNED frame has no storage to share, so a payload decoded in it is a
    /// copy of the same bytes. That is the arm the MCU-shaped and test-built
    /// frames take, and it must stay correct rather than fast.
    #[test]
    fn an_owned_frame_yields_a_copy_with_the_same_bytes() {
        let payload = b"payload in an owned frame";
        let push = crate::push_build::build_push_literal("demo/own", payload).expect("a push");
        let frame = RxBytes::from(push.encode_to_vec());

        let borrowed = Push::decode(&mut SceCursor::new(frame.as_slice())).expect("decodes");
        let owned = borrowed
            .try_into_owned_in_origin::<RxShared>(&frame)
            .expect("projects");

        assert_eq!(payload_of(&owned), payload);
        match &owned.body {
            PushOwnedVariant::CodecZenohMsgPut(put) => {
                let MsgPutExtensionsHas0x12::NotHas0x12 { payload: field, .. } =
                    &put.extensions_has_0x12
                else {
                    panic!("an inline payload");
                };
                assert!(!field.is_shared(), "an owned frame has nothing to share");
            }
            other => panic!("expected a Put body, got {other:?}"),
        }
    }

    /// `subslice` is relative to the bytes it is called on, not to the storage
    /// behind them, and refuses a range outside them.
    #[test]
    fn a_subslice_is_relative_to_its_own_bytes() {
        let storage: Arc<dyn RxStorage> = Arc::new(vec![0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let frame = RxBytes::shared(storage.clone(), 2..9).expect("inside");
        assert_eq!(frame.as_slice(), &[2, 3, 4, 5, 6, 7, 8]);

        let inner = frame.subslice(1..4).expect("inside the frame");
        assert_eq!(
            inner.as_slice(),
            &[3, 4, 5],
            "1..4 of THE FRAME, not of the storage"
        );
        assert!(inner.is_shared());

        assert!(frame.subslice(0..8).is_none(), "past the end of the frame");
        // Built from variables: a literal `3..2` is a lint error, and a reversed
        // range arriving from a computation is exactly the input this guards.
        let (from, to) = (3usize, 2usize);
        assert!(frame.subslice(from..to).is_none(), "reversed");
        assert_eq!(
            frame.subslice(7..7).expect("empty at the end").as_slice(),
            &[] as &[u8]
        );
    }
}
