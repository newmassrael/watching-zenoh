// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pull of a frame's records, every kind lent: each record's body is read
//! where it lies as soon as its kind is read, and handed over.

use super::*;

/// The records of `payload`, a frame's, each read where it lies as soon as its kind is read, judged
/// by the owned rule, and handed to `each`, until `each` takes no more, a transport message begins,
/// a record does not decode, or the payload ends: how far the pull read, and whether `each` ended
/// it with a record still unread. A transport message begins where the last record ends and is the
/// batch's to read.
///
/// Every consumer reads every body it is handed, and a record's end is known only once its body is
/// read, so the body is read in the step that reads its kind: one cursor goes through the payload
/// once, with no record handed out unread to be passed over by the next step.
pub(super) fn hand_records<'f>(
    payload: &'f [u8],
    each: &mut dyn EachRecord<'f>,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    let mut cursor = SceCursor::new(payload);
    while let Some(mid) = record_at(&cursor) {
        if !lend_next(mid, &mut cursor, each)? {
            let read = payload.len().saturating_sub(cursor.remaining());
            return Ok((read, record_at(&cursor).is_some()));
        }
    }
    Ok((payload.len().saturating_sub(cursor.remaining()), false))
}

/// The id of the record at `cursor`; `None` at the end of the payload, and where a transport
/// message begins.
fn record_at(cursor: &SceCursor<'_>) -> Option<u8> {
    let mid = cursor.peek_u8().ok()? & 0x1F;
    (!is_transport_mid(mid)).then_some(mid)
}

/// The record at `cursor`, whose id is `mid`, read past and handed to `each`; what `each` said of
/// taking another. A MID this build has no decoder for takes the rest of the payload as one skipped
/// record, as the owned walk's `Unknown` does: its length is unknowable.
fn lend_next<'f>(
    mid: u8,
    cursor: &mut SceCursor<'f>,
    each: &mut dyn EachRecord<'f>,
) -> Result<bool, crate::parse_error::InboundParseError> {
    match mid {
        // What the build reads off the wire (`rx-push`, `rx-response`, `rx-control`): a kind it
        // did not ask for is a MID with no decoder here, and ends the pull of its frame.
        #[cfg(all(feature = "codec-push", feature = "rx-push"))]
        wire_const::N_MID_PUSH => lend_body::<PushRead>(cursor, each),
        #[cfg(feature = "codec-request")]
        wire_const::N_MID_REQUEST => lend_body::<super::RequestRead>(cursor, each),
        #[cfg(all(feature = "codec-response", feature = "rx-response"))]
        wire_const::N_MID_RESPONSE => lend_body::<super::ResponseRead>(cursor, each),
        #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
        wire_const::N_MID_RESPONSE_FINAL => {
            lend_body::<wz_codecs::response_final::ResponseFinalView>(cursor, each)
        }
        #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
        wire_const::N_MID_DECLARE => lend_body::<wz_codecs::declare::DeclareView>(cursor, each),
        #[cfg(feature = "rx-control")]
        wire_const::N_MID_INTEREST => lend_body::<wz_codecs::interest::InterestView>(cursor, each),
        // Read and judged, and handed over as itself only where a heap host reads it
        // ([`BodySlot::Oam`]).
        #[cfg(feature = "rx-control")]
        wire_const::N_MID_OAM => lend_body::<wz_codecs::oam::OamView>(cursor, each),
        _ => {
            cursor
                .advance(cursor.remaining())
                .map_err(crate::parse_error::InboundParseError::Codec)?;
            each.take_record(WalkedRecord::Skipped)
        }
    }
}

/// The body of the record at `cursor`, of the kind its view `V` reads, read where the payload
/// lies and handed to `each`. Out of line and one per kind, so the frame holds the one body only
/// while its record is handed over; what follows the view's making is the one walk every kind
/// shares (`lend_slot`), where each kind wrote out its own read, judgement and hand-over.
#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    feature = "codec-request",
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
#[inline(never)]
fn lend_body<'f, V: LentBody<'f>>(
    cursor: &mut SceCursor<'f>,
    each: &mut dyn EachRecord<'f>,
) -> Result<bool, crate::parse_error::InboundParseError> {
    let mut view = V::default();
    lend_slot(view.slot(), cursor, each)
}

/// `body` read at `cursor`, judged by the owned rule, and handed to `each`; what `each` said
/// of taking another.
#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    feature = "codec-request",
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
#[inline(never)]
fn lend_slot<'f>(
    mut body: BodySlot<'_, 'f>,
    cursor: &mut SceCursor<'f>,
    each: &mut dyn EachRecord<'f>,
) -> Result<bool, crate::parse_error::InboundParseError> {
    body.read(cursor)?;
    // The session's namespace strips the record's key in place or drops it, before it is lent.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    if let Some(ingress) = each.ingress() {
        if !body.admit(ingress) {
            each.refuse_record(body.walked());
            return Ok(true);
        }
    }
    each.take_record(body.walked())
}

/// The view a kind of record is read into where the payload lies, as the walk holds it.
#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    feature = "codec-request",
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
trait LentBody<'f>: Default {
    /// The view lent to the one walk every kind shares.
    fn slot(&mut self) -> BodySlot<'_, 'f>;
}

/// The view of one record, of its kind, lent to the walk that reads it and hands it over.
#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    feature = "codec-request",
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
enum BodySlot<'v, 'f> {
    /// A Push.
    #[cfg(all(feature = "codec-push", feature = "rx-push"))]
    Push(&'v mut PushRead<'f>),
    /// A Request.
    #[cfg(feature = "codec-request")]
    Request(&'v mut super::RequestRead<'f>),
    /// A Response.
    #[cfg(all(feature = "codec-response", feature = "rx-response"))]
    Response(&'v mut super::ResponseRead<'f>),
    /// A ResponseFinal.
    #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
    ResponseFinal(&'v mut wz_codecs::response_final::ResponseFinalView<'f>),
    /// A Declare.
    #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
    Declare(&'v mut wz_codecs::declare::DeclareView<'f>),
    /// An Interest.
    #[cfg(feature = "rx-control")]
    Interest(&'v mut wz_codecs::interest::InterestView<'f>),
    /// An Oam: read and judged, and handed over as itself only where a heap host reads it.
    #[cfg(feature = "rx-control")]
    Oam(&'v mut wz_codecs::oam::OamView<'f>),
}

#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    feature = "codec-request",
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
impl<'f> BodySlot<'_, 'f> {
    /// Read the body at `cursor` into the view and judge it by the owned rule.
    fn read(
        &mut self,
        cursor: &mut SceCursor<'f>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        match self {
            #[cfg(all(feature = "codec-push", feature = "rx-push"))]
            Self::Push(view) => read_push(cursor, view),
            #[cfg(feature = "codec-request")]
            Self::Request(view) => read_request(cursor, view),
            #[cfg(all(feature = "codec-response", feature = "rx-response"))]
            Self::Response(view) => read_response(cursor, view),
            #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
            Self::ResponseFinal(view) => read_response_final(cursor, view),
            #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
            Self::Declare(view) => read_declare(cursor, view),
            #[cfg(feature = "rx-control")]
            Self::Interest(view) => read_interest(cursor, view),
            #[cfg(feature = "rx-control")]
            Self::Oam(view) => read_oam(cursor, view),
        }
    }

    /// The body as the walk hands it over, lent for the call.
    fn walked(&self) -> WalkedRecord<'_, 'f> {
        use crate::driver_loop::RecordView;
        match self {
            #[cfg(all(feature = "codec-push", feature = "rx-push"))]
            Self::Push(view) => WalkedRecord::Lent(RecordView::Push(view)),
            #[cfg(feature = "codec-request")]
            Self::Request(view) => WalkedRecord::Lent(RecordView::Request(view)),
            #[cfg(all(feature = "codec-response", feature = "rx-response"))]
            Self::Response(view) => WalkedRecord::Lent(RecordView::Response(view)),
            #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
            Self::ResponseFinal(view) => WalkedRecord::Lent(RecordView::ResponseFinal(view)),
            #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
            Self::Declare(view) => WalkedRecord::Lent(RecordView::Declare(view)),
            #[cfg(feature = "rx-control")]
            Self::Interest(view) => WalkedRecord::Lent(RecordView::Interest(view)),
            // A heap host reads an Oam (the topology of a mesh); a build with no allocator has no
            // reader of it and hands it over as a skipped record ([`WalkedRecord::Skipped`]).
            #[cfg(all(feature = "rx-control", feature = "alloc"))]
            Self::Oam(view) => WalkedRecord::Lent(RecordView::Oam(view)),
            #[cfg(all(feature = "rx-control", not(feature = "alloc")))]
            Self::Oam(_) => WalkedRecord::Skipped,
        }
    }

    /// Whether `ingress` keeps the body, its key expression changed in place to what the session
    /// reads it as.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn admit(&mut self, ingress: &mut dyn crate::lent_ingress::LentIngress) -> bool {
        match self {
            #[cfg(all(feature = "codec-push", feature = "rx-push"))]
            Self::Push(view) => ingress.push(&mut view.view.keyexpr),
            #[cfg(feature = "codec-request")]
            Self::Request(view) => ingress.keyed(&mut view.view.keyexpr),
            #[cfg(all(feature = "codec-response", feature = "rx-response"))]
            Self::Response(view) => ingress.keyed(&mut view.view.keyexpr),
            #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
            Self::ResponseFinal(_) => true,
            #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
            Self::Declare(view) => ingress.declare(view),
            #[cfg(feature = "rx-control")]
            Self::Interest(view) => ingress.interest(view),
            #[cfg(feature = "rx-control")]
            Self::Oam(_) => true,
        }
    }
}

#[cfg(all(feature = "codec-push", feature = "rx-push"))]
impl<'f> LentBody<'f> for PushRead<'f> {
    fn slot(&mut self) -> BodySlot<'_, 'f> {
        BodySlot::Push(self)
    }
}

#[cfg(feature = "codec-request")]
impl<'f> LentBody<'f> for super::RequestRead<'f> {
    fn slot(&mut self) -> BodySlot<'_, 'f> {
        BodySlot::Request(self)
    }
}

#[cfg(all(feature = "codec-response", feature = "rx-response"))]
impl<'f> LentBody<'f> for super::ResponseRead<'f> {
    fn slot(&mut self) -> BodySlot<'_, 'f> {
        BodySlot::Response(self)
    }
}

#[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
impl<'f> LentBody<'f> for wz_codecs::response_final::ResponseFinalView<'f> {
    fn slot(&mut self) -> BodySlot<'_, 'f> {
        BodySlot::ResponseFinal(self)
    }
}

#[cfg(all(feature = "codec-declare", feature = "rx-control"))]
impl<'f> LentBody<'f> for wz_codecs::declare::DeclareView<'f> {
    fn slot(&mut self) -> BodySlot<'_, 'f> {
        BodySlot::Declare(self)
    }
}

#[cfg(feature = "rx-control")]
impl<'f> LentBody<'f> for wz_codecs::interest::InterestView<'f> {
    fn slot(&mut self) -> BodySlot<'_, 'f> {
        BodySlot::Interest(self)
    }
}

#[cfg(feature = "rx-control")]
impl<'f> LentBody<'f> for wz_codecs::oam::OamView<'f> {
    fn slot(&mut self) -> BodySlot<'_, 'f> {
        BodySlot::Oam(self)
    }
}
