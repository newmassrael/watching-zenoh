// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A Request whose body is a Put or a Del: a publication whose sender asks to be told it arrived.
//! zenoh-pico's receive hands its sample to the subscribers its key reaches, as the Push of that
//! body would be handed, then answers the request id with a Final
//! (`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_REQUEST_PUT: {` and
//! @ `_z_n_msg_make_response_final(&final, req->_rid);`). zenoh's decoder reads no such body
//! (`commons/zenoh-codec/src/zenoh/mod.rs` @ `id::QUERY => RequestBody::Query(codec.read(&mut *reader)?),`),
//! which a build without `request-put-del` holds to by refusing it as it reads it, so a build that
//! reads one answers it as zenoh-pico does. The subscribers are handed the publication here, as the
//! Push record or the owned Push of its body; the queryables' side owes its Final
//! (`QueryPeer::dispatch_request`, `QueryPeer::pin_request_in_place`).

#[cfg(all(feature = "rx-push", feature = "storage-profile"))]
use super::{PushExts, PushRead, RequestRead};

/// The bits of a network message's header that name its kind; the three above them are its flags.
#[cfg(any(
    all(feature = "rx-push", feature = "storage-profile"),
    all(
        feature = "alloc",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    )
))]
const MID: u8 = 0x1f;

/// The header of the Push that carries what a Request whose header is `header` carries: the
/// Request's flags, which say the same of the key and the chain in either, under the Push's kind.
#[cfg(any(
    all(feature = "rx-push", feature = "storage-profile"),
    all(
        feature = "alloc",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    )
))]
const fn push_header(header: u8) -> u8 {
    (header & !MID) | wz_codecs::wire_const::N_MID_PUSH
}

/// The Push record of the publication `request` carries, read as the reader of a Push keeps it: the
/// Request's key and chain, its Put or Del, and the entries a delivery reads, the QoS and the
/// timestamp stack of the Request's own chain and the attachment and the source info its reader
/// kept of its body's (`RequestExts::publication`). `None` for a Request whose body is no
/// publication.
// Out of line: every lend of a publication (the subscribers' side, an engine's own) builds it here.
#[cfg(all(feature = "rx-push", feature = "storage-profile"))]
#[inline(never)]
pub(crate) fn publication_read<'f>(request: &RequestRead<'f>) -> Option<PushRead<'f>> {
    use wz_codecs::push::{PushView, PushViewVariant};
    use wz_codecs::request::RequestViewVariant;
    let view = &request.view;
    let body = match &view.body {
        RequestViewVariant::CodecZenohMsgPut(put) => PushViewVariant::CodecZenohMsgPut(put.clone()),
        RequestViewVariant::CodecZenohMsgDel(del) => PushViewVariant::CodecZenohMsgDel(del.clone()),
        _ => return None,
    };
    Some(PushRead {
        view: PushView {
            header: push_header(view.header),
            keyexpr: view.keyexpr.clone(),
            extensions: view.extensions.clone(),
            body,
        },
        exts: PushExts {
            #[cfg(feature = "pubsub-qos")]
            qos: request.exts.qos.clone(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: request.exts.ts_stack.is_some(),
            ..request.exts.publication.clone()
        },
        // A publication is handed to this node's subscribers alone, and no router relays it.
        #[cfg(wz_relay_wire)]
        tail: &[],
    })
}

/// The entries of the chain of the Put or the Del `view` carries that a Push's delivery reads,
/// found by walks of the chain, the shared-memory marker of a Put not among them: what the
/// Request's reader keeps (`RequestExts::walked`), for a test that holds the reader to it.
#[cfg(all(test, feature = "rx-push", feature = "storage-profile"))]
pub(crate) fn walked_publication<'f>(view: &wz_codecs::request::RequestView<'f>) -> PushExts<'f> {
    use crate::ext_header::body_eid;
    use crate::ext_view::{last_of_each_in, walked, walked_from};
    use wz_codecs::request::RequestViewVariant;
    let [attachment, source_info] = match &view.body {
        RequestViewVariant::CodecZenohMsgPut(put) => last_of_each_in(
            walked_from(crate::put_payload::view_chain(put).map(|(rest, _)| entries_of(rest))),
            [body_eid::PUT_ATTACHMENT, body_eid::SOURCE_INFO],
        ),
        RequestViewVariant::CodecZenohMsgDel(del) => last_of_each_in(
            walked(del.extensions.as_option()),
            [body_eid::DEL_ATTACHMENT, body_eid::SOURCE_INFO],
        ),
        _ => [None, None],
    };
    let mut kept = PushExts::default();
    #[cfg(feature = "pubsub-attachment")]
    {
        kept.attachment = attachment;
    }
    #[cfg(feature = "pubsub-source-info")]
    {
        kept.source_info = source_info;
    }
    #[cfg(not(feature = "pubsub-attachment"))]
    let _ = attachment;
    #[cfg(not(feature = "pubsub-source-info"))]
    let _ = source_info;
    kept
}

/// The entries of a Put's chain other than the shared-memory marker, walked from the frame they lie
/// in, for as long as the frame.
#[cfg(all(test, feature = "rx-push", feature = "storage-profile"))]
fn entries_of<'f>(
    rest: &sce_forge_runtime::codec::Without<
        sce_forge_runtime::codec::ListView<'f, wz_codecs::ext_entry::ExtEntryWalk, 0>,
    >,
) -> impl Iterator<Item = wz_codecs::ext_entry::ExtEntryView<'f>> {
    sce_forge_runtime::codec::Entries::entries(rest)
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
/// that asks its publication be answered writes it: what a test hands a node.
#[cfg(all(test, feature = "alloc"))]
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
