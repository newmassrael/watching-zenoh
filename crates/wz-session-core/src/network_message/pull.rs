// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pull of a frame's records, every kind lent: each record's body is read
//! where it lies as soon as its kind is read, and handed over.

use super::*;
#[cfg(any(
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
use sce_forge_runtime::codec::SceReader;
// Of this module's own: it tells an id of neither message space in every build that pulls records,
// those that read no kind among them.
use wz_codecs::wire_const;

/// The records of `payload`, a frame's, each read where it lies as soon as its kind is read, judged
/// by the owned rule, and handed to `each`, until `each` takes no more, a transport message begins,
/// a record does not decode, or the payload ends: how far the pull read, up to a record `each` left
/// and not past it, and whether `each` ended it with a record still unread. A transport message
/// begins where the last record ends and is the batch's to read. `each` is asked whether it takes a
/// record that follows one it was handed, and a Request, before it is read ([`EachRecord::takes`]),
/// whether it leaves one that answers a get, or a Declare, or a first one that may answer a close
/// ([`EachRecord::leaves_answer`]),
/// what it knows of a Push by its bytes ([`EachRecord::take_known`]), which it hands itself, and,
/// once the read of a Request or of a reply has returned, whether it reads on
/// ([`EachRecord::asked_read`]). While `each` keeps a Request to hand later
/// ([`EachRecord::stands_behind`]), a record of any other kind is handed to it whole and unread
/// ([`EachRecord::keep_in_line`]).
///
/// Every consumer reads every body it is handed, and a record's end is known only once its body is
/// read, so the body is read in the step that reads its kind: one cursor goes through the payload
/// once, with no record handed out unread to be passed over by the next step.
// Compiled for each consumer: a payload holds one record as often as it holds many, so what the
// walk asks of its consumer costs a frame as much as what it reads, and a program walks its
// records into one sink.
pub(super) fn hand_records<'f, E: EachRecord<'f>>(
    rules: crate::ext_admit::ChainRules,
    payload: &'f [u8],
    each: &mut E,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    let mut cursor = SceCursor::new(payload);
    let read = |cursor: &SceCursor<'_>| payload.len().saturating_sub(cursor.remaining());
    // Whether the consumer is asked what it knows of the Pushes still to come, and whether it just
    // was: the record its run ended at is read, not asked of again.
    let (mut asks, mut asked) = (true, false);
    // Whether the records from here on stand behind a Request the consumer keeps, and whether the one at
    // the front was given back by it, to be handed as one that stands behind none.
    let (mut behind, mut goes_past) = (each.stands_behind(), false);
    while let Some(mid) = record_at(&cursor) {
        let at = read(&cursor);
        let ahead = payload.get(at..).unwrap_or_default();
        let (follows, request) = (at != 0, is_request(mid));
        if (follows || request) && !each.takes(ahead, follows, request) {
            core::hint::cold_path();
            return Ok((at, true));
        }
        if behind && !request && !core::mem::take(&mut goes_past) {
            match keep_behind(rules, payload, mid, &mut cursor, each)? {
                super::InLine::Kept => {}
                super::InLine::Left => return Ok((at, true)),
                super::InLine::Handed => goes_past = true,
            }
            continue;
        }
        if (super::may_be_left(mid) || (!follows && super::may_end_a_close(&[mid])))
            && each.leaves_answer(ahead)
        {
            core::hint::cold_path();
            return Ok((at, true));
        }
        let mut alone = false;
        if asks && !behind && is_push(mid) {
            // A Push the host knows by its bytes is at the front, asked of before the walk is made: a
            // walk is made for the other kinds and for the first Push of a key.
            core::hint::cold_path();
            if !asked {
                let known = each.take_known(payload.get(at..).unwrap_or_default());
                if known != 0 {
                    cursor
                        .advance(known)
                        .map_err(crate::parse_error::InboundParseError::Codec)?;
                    asked = true;
                    continue;
                }
            }
            asks = each.asks_known();
            alone = asks;
        }
        asked = false;
        let lent = lend_next(rules, mid, &mut cursor, each);
        let left = (request || is_reply(mid)) && each.asked_read(lent.is_ok(), request);
        if let Err(err) = lent {
            core::hint::cold_path();
            leave_undecoded(each, mid, ahead);
            return Err(err);
        }
        #[cfg(wz_requests_stay)]
        if request && each.stays() {
            core::hint::cold_path();
            return Ok((at, true));
        }
        if left {
            return Ok((read(&cursor), true));
        }
        if request {
            behind = each.stands_behind();
        }
        if alone {
            core::hint::cold_path();
            each.read_alone(payload.get(at..read(&cursor)).unwrap_or_default());
        }
    }
    Ok((read(&cursor), false))
}

/// The record at `cursor`, whose id is `mid`, behind a Request `each` keeps: read for its length alone
/// and handed to it whole ([`EachRecord::keep_in_line`]). The cursor is past one it keeps, and where
/// it was before any other.
// Out of line: the walk of records that stand behind nothing asks nothing of this.
#[cold]
#[inline(never)]
fn keep_behind<'f, E: EachRecord<'f>>(
    rules: crate::ext_admit::ChainRules,
    payload: &'f [u8],
    mid: u8,
    cursor: &mut SceCursor<'f>,
    each: &mut E,
) -> Result<super::InLine, crate::parse_error::InboundParseError> {
    let at = payload.len().saturating_sub(cursor.remaining());
    let ahead = payload.get(at..).unwrap_or_default();
    each.step_over(true);
    let lent = lend_next(rules, mid, cursor, each);
    each.step_over(false);
    if let Err(err) = lent {
        leave_undecoded(each, mid, ahead);
        return Err(err);
    }
    let read = ahead.len().saturating_sub(cursor.remaining());
    let kept = each.keep_in_line(ahead.get(..read).unwrap_or_default());
    if kept != super::InLine::Kept {
        *cursor = SceCursor::new(payload);
        cursor
            .advance(at)
            .map_err(crate::parse_error::InboundParseError::Codec)?;
    }
    Ok(kept)
}

/// The record of kind `mid` at the front of `ahead` does not decode. Nothing says where one ends, so
/// what follows it is left with it.
#[inline(always)]
fn leave_undecoded<'f, E: EachRecord<'f>>(each: &mut E, mid: u8, ahead: &[u8]) {
    #[cfg(wz_tells_undecoded)]
    each.leave_undecoded(crate::dropped::Undecoded {
        kind: mid,
        bytes: ahead.len(),
        broken: true,
        ends_link: false,
    });
    #[cfg(not(wz_tells_undecoded))]
    let _ = (each, mid, ahead);
}

/// Whether the record at the front of `ahead` ends what was asked for and says nothing else: a
/// ResponseFinal, or a Declare whose body is the final of an Interest's answer. A look alone, at what
/// says the kind: whether the record is one a session takes is said by the read behind it.
#[cfg(any(feature = "session-unicast", wz_group_frames))]
#[cold]
pub(crate) fn ends_an_ask(ahead: &[u8]) -> bool {
    match record_at(&SceCursor::new(ahead)) {
        #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
        Some(wire_const::N_MID_RESPONSE_FINAL) => true,
        #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
        Some(wire_const::N_MID_DECLARE) => super::declared_body(ahead).is_some_and(|body| {
            body.peek_u8()
                .is_ok_and(|head| head & 0x1F == wire_const::D_MID_FINAL)
        }),
        _ => false,
    }
}

/// The id of the record at `cursor`; `None` at the end of the payload, and where a transport
/// message begins.
fn record_at(cursor: &SceCursor<'_>) -> Option<u8> {
    let mid = cursor.peek_u8().ok()? & 0x1F;
    (!is_transport_mid(mid)).then_some(mid)
}

/// Whether `mid` names a Request, in a build that reads one.
fn is_request(mid: u8) -> bool {
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    {
        mid == wire_const::N_MID_REQUEST
    }
    #[cfg(not(all(feature = "codec-request", feature = "rx-request")))]
    {
        let _ = mid;
        false
    }
}

/// Whether `mid` names a Response or a ResponseFinal, in a build whose walk may leave one for its
/// host.
fn is_reply(mid: u8) -> bool {
    #[cfg(wz_asked_replies)]
    {
        matches!(
            mid,
            wire_const::N_MID_RESPONSE | wire_const::N_MID_RESPONSE_FINAL
        )
    }
    #[cfg(not(wz_asked_replies))]
    {
        let _ = mid;
        false
    }
}

/// Whether `mid` names a Push, in a build that reads one.
fn is_push(mid: u8) -> bool {
    #[cfg(all(feature = "codec-push", feature = "rx-push"))]
    {
        mid == wire_const::N_MID_PUSH
    }
    #[cfg(not(all(feature = "codec-push", feature = "rx-push")))]
    {
        let _ = mid;
        false
    }
}

/// The record at `cursor`, whose id is `mid`, read past and handed to `each`. A network id this build
/// has no decoder for takes the rest of the payload as one skipped record, as the owned walk's
/// `Unknown` does: its length is unknowable. An id of neither space is a record that does not decode,
/// in every build.
///
/// The view of each kind is made in a body of that kind's own (`lend_view`), so the frame a
/// record is handed over from holds its own kind's view and no larger one: a Push is handed from
/// beside a Push's view, never from beside the room a Request's needs.
#[inline]
fn lend_next<'f, E: EachRecord<'f>>(
    rules: crate::ext_admit::ChainRules,
    mid: u8,
    cursor: &mut SceCursor<'f>,
    each: &mut E,
) -> Result<(), crate::parse_error::InboundParseError> {
    // A build that reads no kind of record judges no chain.
    #[cfg(not(any(
        all(feature = "codec-push", feature = "rx-push"),
        all(feature = "codec-request", feature = "rx-request"),
        all(feature = "codec-response", feature = "rx-response"),
        all(feature = "codec-response-final", feature = "rx-response"),
        feature = "rx-control"
    )))]
    let _ = rules;
    match mid {
        // What the build reads off the wire (`rx-push`, `rx-response`, `rx-control`): a kind it
        // did not ask for is a MID with no decoder here, and ends the pull of its frame.
        #[cfg(all(feature = "codec-push", feature = "rx-push"))]
        wire_const::N_MID_PUSH => lend_view::<PushRead<'f>, E>(rules, cursor, each),
        #[cfg(all(feature = "codec-request", feature = "rx-request"))]
        wire_const::N_MID_REQUEST => lend_view::<super::RequestRead<'f>, E>(rules, cursor, each),
        // A build that answers no query and hands no publication reads no Request: one that
        // arrives is refused by name and ends the walk of its frame, as a Put or a Del body is
        // refused where the build names neither (`CodecError::VariantArmNotBuilt`).
        #[cfg(all(feature = "codec-request", not(feature = "rx-request")))]
        wire_const::N_MID_REQUEST => Err(crate::parse_error::InboundParseError::Codec(
            sce_forge_runtime::codec::CodecError::VariantArmNotBuilt,
        )),
        #[cfg(all(feature = "codec-response", feature = "rx-response"))]
        wire_const::N_MID_RESPONSE => lend_view::<super::ResponseRead<'f>, E>(rules, cursor, each),
        #[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
        wire_const::N_MID_RESPONSE_FINAL => {
            lend_view::<wz_codecs::response_final::ResponseFinalView<'f>, E>(rules, cursor, each)
        }
        #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
        wire_const::N_MID_DECLARE => {
            lend_view::<wz_codecs::declare::DeclareView<'f>, E>(rules, cursor, each)
        }
        #[cfg(feature = "rx-control")]
        wire_const::N_MID_INTEREST => {
            if each.passes_interest() {
                return pass_interest(rules, cursor);
            }
            lend_view::<wz_codecs::interest::InterestView<'f>, E>(rules, cursor, each)
        }
        // Read and judged, and handed over as itself only where a heap host reads it
        // (`OamView`'s [`LentView::walked`]).
        #[cfg(feature = "rx-control")]
        wire_const::N_MID_OAM => lend_view::<wz_codecs::oam::OamView<'f>, E>(rules, cursor, each),
        // Both originals fail the read there (`vendor/zenoh-pico/src/protocol/codec/network.c` @
        // `_Z_INFO("Unknown message type received: %d", _Z_MID(*header));` and
        // `commons/zenoh-codec/src/network/mod.rs` @ `_ => return Err(DidntRead),`).
        _ if !wire_const::is_wire_front(mid) => {
            Err(crate::parse_error::InboundParseError::UnassignedId { id: mid })
        }
        _ => {
            let bytes = cursor.remaining();
            cursor
                .advance(bytes)
                .map_err(crate::parse_error::InboundParseError::Codec)?;
            #[cfg(wz_tells_undecoded)]
            each.leave_undecoded(crate::dropped::Undecoded {
                kind: mid,
                bytes,
                broken: false,
                ends_link: false,
            });
            each.take_record(WalkedRecord::Skipped)
        }
    }
}

/// A record of kind `V` read at `cursor`, judged, offered to the consumer's namespace and handed to
/// `each`. One body for each kind, out of line, so a kind's frame is as large as its own view, and
/// the consumer's hand of the kind is compiled into it ([`hand_over`]).
#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    all(feature = "codec-request", feature = "rx-request"),
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
#[inline(never)]
fn lend_view<'f, V: LentView<'f>, E: EachRecord<'f>>(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'f>,
    each: &mut E,
) -> Result<(), crate::parse_error::InboundParseError> {
    V::lend(rules, cursor, |view| {
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-request",
            feature = "rx-request",
            feature = "session-unicast"
        ))]
        if let Some(key) = each.kept_key() {
            if !view.name(key) {
                return Ok(());
            }
        }
        // The session's namespace strips the record's key in place or drops it, before it is lent.
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        let kept = each.admit(|ingress| view.admit(ingress));
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        if let Some(sender) = each.sender() {
            view.scope(sender);
        }
        hand_over(
            each,
            view.walked(),
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            kept,
        )
    })
}

/// `one`, a record just read, handed to `each`, or to no reader where the namespace dropped it
/// (`kept` false). Compiled into each kind's read: `one` names its kind there as a constant, so the
/// consumer's hand of that kind alone is compiled in its place and no kind is asked of the record at
/// run time; each kind's hand is in one read only, as each case of one `switch` is.
#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    all(feature = "codec-request", feature = "rx-request"),
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
#[inline(always)]
fn hand_over<'f, E: EachRecord<'f>>(
    each: &mut E,
    one: WalkedRecord<'_, 'f>,
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))] kept: bool,
) -> Result<(), crate::parse_error::InboundParseError> {
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    if !kept {
        refuse(each, one);
        return Ok(());
    }
    each.take_record(one)
}

/// `one`, which the namespace dropped, handed to `each` to be counted and read no further. Of no
/// kind: one body for each consumer, out of every kind's read.
#[cfg(all(
    any(feature = "routing-namespace", feature = "multicast-declarations"),
    any(
        all(feature = "codec-push", feature = "rx-push"),
        all(feature = "codec-request", feature = "rx-request"),
        all(feature = "codec-response", feature = "rx-response"),
        all(feature = "codec-response-final", feature = "rx-response"),
        feature = "rx-control"
    )
))]
#[cold]
#[inline(never)]
fn refuse<'f, E: EachRecord<'f>>(each: &mut E, one: WalkedRecord<'_, 'f>) {
    each.refuse_record(one);
}

/// One kind of record, read at a cursor and handed on as its view.
#[cfg(any(
    all(feature = "codec-push", feature = "rx-push"),
    all(feature = "codec-request", feature = "rx-request"),
    all(feature = "codec-response", feature = "rx-response"),
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
trait LentView<'f>: Sized {
    /// Read one at `cursor`, judge it by the owned rule, `rules` being the link's, and answer what
    /// `hand` does of it, which is not called of a record that does not decode or is refused.
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError>;

    /// Read the record as the member of a group tagged `sender`, or a link's one peer (0), sent it: a
    /// Declare names its entity by the sender's own id, and no other kind names one.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[inline(always)]
    fn scope(&mut self, _sender: u64) {}

    /// The record as the walk hands it over, lent for the call.
    fn walked(&self) -> WalkedRecord<'_, 'f>;

    /// Name the record by `key`, a key expression written out whole, in place of the key it was
    /// sent with: a Request kept to dispatch later, whose key was resolved as it was first read
    /// (`crate::driver_loop::LentWalk::kept`). Whether `key` is one a record can be named by; a
    /// kind that names no key keeps none.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast"
    ))]
    fn name(&mut self, _key: &'f str) -> bool {
        true
    }

    /// Whether `ingress` keeps the record, its key expression changed in place to what the session
    /// reads it as: every record that names none is kept.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn admit(&mut self, _ingress: &mut dyn crate::lent_ingress::LentIngress) -> bool {
        true
    }
}

/// A record whose view is read whole from the frame's reader, its chains judged as a message of kind
/// `envelope` in the read's one walk: `lend` reads the view in its own frame and hands it from there
/// ([`hand_read`]).
#[cfg(any(
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
#[inline]
fn lend_where_read<'f>(
    rules: crate::ext_admit::ChainRules,
    envelope: crate::ext_admit::NetworkEnvelope,
    cursor: &mut SceCursor<'f>,
    lend: impl FnOnce(
        &mut SceReader<'f>,
        &mut crate::ext_admit::ChainAdmission<'f>,
    ) -> Result<(), crate::parse_error::InboundParseError>,
) -> Result<(), crate::parse_error::InboundParseError> {
    use crate::ext_admit::{ChainAdmission, ExtCarrier};
    let mut hook = ChainAdmission::new(rules, ExtCarrier::Network(envelope));
    match hook.read(cursor, lend) {
        Ok(handed) => handed,
        Err(error) => {
            core::hint::cold_path();
            hook.admitted(Err(error))
        }
    }
}

/// An Interest the consumer passes ([`EachRecord::passes_interest`]), read at `cursor` and judged as
/// one handed is, and handed to nobody. One body for every consumer, apart from the read of one
/// handed: it lends no view, so it fills no place to lend one from.
#[cfg(feature = "rx-control")]
#[inline(never)]
fn pass_interest(
    rules: crate::ext_admit::ChainRules,
    cursor: &mut SceCursor<'_>,
) -> Result<(), crate::parse_error::InboundParseError> {
    lend_where_read(
        rules,
        crate::ext_admit::NetworkEnvelope::Interest,
        cursor,
        |reader, hook| {
            // What the read refused is the frame's verdict, which the reader keeps.
            let _ = wz_codecs::interest::InterestView::read_with(reader, hook);
            Ok(())
        },
    )
}

/// Hand the `view` a record of [`lend_where_read`] was read as, where its frame was read clean.
#[cfg(any(
    all(feature = "codec-response-final", feature = "rx-response"),
    feature = "rx-control"
))]
#[inline]
fn hand_read<V>(
    reader: &SceReader<'_>,
    view: &mut V,
    hand: impl FnOnce(&mut V) -> Result<(), crate::parse_error::InboundParseError>,
) -> Result<(), crate::parse_error::InboundParseError> {
    // The frame's own refusal is the answer, which the cursor gives, the entry a chain refused named
    // by the hook.
    if !reader.clean() {
        return Ok(());
    }
    hand(view)
}

#[cfg(all(feature = "codec-push", feature = "rx-push"))]
impl<'f> LentView<'f> for PushRead<'f> {
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        let mut view = Self::default();
        read_push(rules, cursor, &mut view)?;
        hand(&mut view)
    }

    fn walked(&self) -> WalkedRecord<'_, 'f> {
        WalkedRecord::Lent(crate::driver_loop::RecordView::Push(self))
    }

    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn admit(&mut self, ingress: &mut dyn crate::lent_ingress::LentIngress) -> bool {
        ingress.push(&mut self.view.keyexpr)
    }
}

#[cfg(all(feature = "codec-request", feature = "rx-request"))]
impl<'f> LentView<'f> for super::RequestRead<'f> {
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        let mut view = Self::default();
        read_request(rules, cursor, &mut view)?;
        hand(&mut view)
    }

    fn walked(&self) -> WalkedRecord<'_, 'f> {
        WalkedRecord::Lent(crate::driver_loop::RecordView::Request(self))
    }

    // The key's id is 0, no declaration's, so the key is read as its suffix alone, whichever space
    // the record named it in.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast"
    ))]
    fn name(&mut self, key: &'f str) -> bool {
        self.set_key(0, Some(key))
    }

    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn admit(&mut self, ingress: &mut dyn crate::lent_ingress::LentIngress) -> bool {
        ingress.keyed(&mut self.view.keyexpr)
    }
}

#[cfg(all(feature = "codec-response", feature = "rx-response"))]
impl<'f> LentView<'f> for super::ResponseRead<'f> {
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        let mut view = Self::default();
        read_response(rules, cursor, &mut view)?;
        hand(&mut view)
    }

    fn walked(&self) -> WalkedRecord<'_, 'f> {
        WalkedRecord::Lent(crate::driver_loop::RecordView::Response(self))
    }

    // An error that names no key is about the query its request id names, so no key is asked of:
    // the rule of an owned one (`crate::namespace`).
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn admit(&mut self, ingress: &mut dyn crate::lent_ingress::LentIngress) -> bool {
        let named = crate::wireexpr_resolve::ViewedParts::of(&self.view.keyexpr.body);
        let no_key = matches!(
            self.view.body,
            wz_codecs::response::ResponseViewVariant::CodecZenohErr(_)
        ) && matches!((named.id, named.suffix), (0, None | Some("")));
        no_key || ingress.keyed(&mut self.view.keyexpr)
    }
}

#[cfg(all(feature = "codec-response-final", feature = "rx-response"))]
impl<'f> LentView<'f> for wz_codecs::response_final::ResponseFinalView<'f> {
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        lend_where_read(
            rules,
            crate::ext_admit::NetworkEnvelope::ResponseFinal,
            cursor,
            |reader, hook| {
                let mut view = Self::default();
                Self::read_into_with(reader, &mut view, hook);
                hand_read(reader, &mut view, hand)
            },
        )
    }

    fn walked(&self) -> WalkedRecord<'_, 'f> {
        WalkedRecord::Lent(crate::driver_loop::RecordView::ResponseFinal(self))
    }
}

#[cfg(all(feature = "codec-declare", feature = "rx-control"))]
impl<'f> LentView<'f> for wz_codecs::declare::DeclareView<'f> {
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        lend_where_read(
            rules,
            crate::ext_admit::NetworkEnvelope::Declare,
            cursor,
            |reader, hook| {
                let mut view = Self::default();
                Self::read_into_with(reader, &mut view, hook);
                hand_read(reader, &mut view, hand)
            },
        )
    }

    fn walked(&self) -> WalkedRecord<'_, 'f> {
        WalkedRecord::Lent(crate::driver_loop::RecordView::Declare(self))
    }

    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[inline(always)]
    fn scope(&mut self, sender: u64) {
        crate::multicast_member_scope::scope(sender, self);
    }

    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn admit(&mut self, ingress: &mut dyn crate::lent_ingress::LentIngress) -> bool {
        ingress.declare(self)
    }
}

#[cfg(feature = "rx-control")]
impl<'f> LentView<'f> for wz_codecs::interest::InterestView<'f> {
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        lend_where_read(
            rules,
            crate::ext_admit::NetworkEnvelope::Interest,
            cursor,
            // Returned, not read into a default of the view: a refused Interest leaves the default
            // behind it, so a place made first is the whole view filled once more.
            |reader, hook| {
                let mut view = Self::read_with(reader, hook);
                hand_read(reader, &mut view, hand)
            },
        )
    }

    fn walked(&self) -> WalkedRecord<'_, 'f> {
        WalkedRecord::Lent(crate::driver_loop::RecordView::Interest(self))
    }

    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn admit(&mut self, ingress: &mut dyn crate::lent_ingress::LentIngress) -> bool {
        ingress.interest(self)
    }
}

#[cfg(feature = "rx-control")]
impl<'f> LentView<'f> for wz_codecs::oam::OamView<'f> {
    fn lend(
        rules: crate::ext_admit::ChainRules,
        cursor: &mut SceCursor<'f>,
        hand: impl FnOnce(&mut Self) -> Result<(), crate::parse_error::InboundParseError>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        lend_where_read(
            rules,
            crate::ext_admit::NetworkEnvelope::Oam,
            cursor,
            |reader, hook| {
                let mut view = Self::default();
                Self::read_into_with(reader, &mut view, hook);
                hand_read(reader, &mut view, hand)
            },
        )
    }

    fn walked(&self) -> WalkedRecord<'_, 'f> {
        // A heap host reads an Oam (the topology of a mesh); a build with no allocator has no
        // reader of it and hands it over as a skipped record ([`WalkedRecord::Skipped`]).
        #[cfg(feature = "alloc")]
        {
            WalkedRecord::Lent(crate::driver_loop::RecordView::Oam(self))
        }
        #[cfg(not(feature = "alloc"))]
        WalkedRecord::Skipped
    }
}
