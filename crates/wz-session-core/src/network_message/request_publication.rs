// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A Request whose body is a Put or a Del: a publication whose sender asks to be told it arrived.
//! zenoh-pico's receive hands its sample to the subscribers its key reaches, as the Push of that
//! body would be handed, then answers the request id with a Final
//! (`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_REQUEST_PUT: {` and
//! @ `_z_n_msg_make_response_final(&final, req->_rid);`). zenoh's decoder reads no such body
//! (`commons/zenoh-codec/src/zenoh/mod.rs` @ `id::QUERY => RequestBody::Query(codec.read(&mut *reader)?),`),
//! which a build without `request-put-del` holds to by refusing it as it reads it, so a build that
//! reads one answers it as zenoh-pico does. The subscribers are handed the publication as a Push's
//! is, read where the Request's reader left it (`super::Publication`), or as the owned Push of its
//! body built here; the queryables' side owes its Final
//! (`QueryPeer::dispatch_request`, `QueryPeer::pin_request_in_place`).

/// The bits of a network message's header that name its kind; the three above them are its flags.
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
const MID: u8 = 0x1f;

/// The header of the Push that carries what a Request whose header is `header` carries: the
/// Request's flags, which say the same of the key and the chain in either, under the Push's kind.
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
const fn push_header(header: u8) -> u8 {
    (header & !MID) | wz_codecs::wire_const::N_MID_PUSH
}

/// The owned Push of the publication `request` carries: its key, its chain and its Put or Del, as
/// the copying receive delivers a Push. `None` for a Request whose body is no publication.
#[cfg(all(
    feature = "alloc",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
pub(crate) fn publication_of(
    request: &crate::wire::RequestOwned,
) -> Option<crate::wire::PushOwned> {
    use crate::wire::{PushOwnedVariant, RequestOwnedVariant};
    let body = match &request.body {
        RequestOwnedVariant::CodecZenohMsgPut(put) => {
            PushOwnedVariant::CodecZenohMsgPut(put.clone())
        }
        RequestOwnedVariant::CodecZenohMsgDel(del) => {
            PushOwnedVariant::CodecZenohMsgDel(del.clone())
        }
        _ => return None,
    };
    Some(crate::wire::PushOwned {
        header: push_header(request.header),
        keyexpr: request.keyexpr.clone(),
        extensions: request.extensions.clone(),
        body,
    })
}

/// The Request of id `rid` that carries what `push` carries, a Put or a Del, written as a sender
/// that asks its publication be answered writes it: what a test hands a node. Compiled where a
/// test hands one, in the tests of `pubsub` or of `slot_observer`, under each module's own
/// conditions on top of this module's.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-declare",
    feature = "pubsub-put",
    any(
        all(
            feature = "codec-response-final",
            feature = "pubsub-delete",
            feature = "pubsub-attachment",
            feature = "pubsub-timestamp"
        ),
        all(
            feature = "codec-frame",
            any(feature = "session-unicast", wz_group_frames),
            feature = "declare-subscriber",
            feature = "rx-push",
            feature = "storage-profile"
        )
    )
))]
pub(crate) fn request_of(
    rid: crate::wire_id::RequestId,
    push: crate::wire::PushOwned,
) -> crate::wire::RequestOwned {
    use crate::wire::{PushOwnedVariant, RequestOwnedVariant};
    let body = match push.body {
        PushOwnedVariant::CodecZenohMsgPut(put) => RequestOwnedVariant::CodecZenohMsgPut(put),
        PushOwnedVariant::CodecZenohMsgDel(del) => RequestOwnedVariant::CodecZenohMsgDel(del),
        PushOwnedVariant::Default { .. } => unreachable!("a test's Push carries a Put or a Del"),
    };
    crate::wire::RequestOwned {
        header: (push.header & !0x1f) | wz_codecs::wire_const::N_MID_REQUEST,
        rid,
        keyexpr: push.keyexpr,
        extensions: push.extensions,
        body,
    }
}
