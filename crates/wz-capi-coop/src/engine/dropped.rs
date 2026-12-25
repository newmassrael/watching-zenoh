// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library's log says of the messages of a peer the session dropped and went on
//! (`wz_session_core::dropped`): the drop, the link or the group it came by, and how many of its
//! kind came by it since it came up. Read and written under the session's lock, where the count
//! lies in the face's row, so a link that is lost starts its next count anew. A build whose log is
//! not compiled in asks none of it (`DroppedLog::WRITES`).

use super::*;
use wz_session_core::declare::remote::DeclKind;
use wz_session_core::driver_loop::LentDeclare;
use wz_session_core::dropped::{Dropped, DroppedLog};
#[cfg(wz_group_senders)]
use wz_session_core::session_zid::SessionZid;
use wz_session_core::text_out::hexadecimal;

/// A zid as zenoh prints it.
fn zid(bytes: &[u8]) -> u128 {
    u128::from_le_bytes(wz_session_core::zid_hex::zid_to_le_array(bytes))
}

/// Say in the log that the session dropped `what`, which the peer of face `face` sent, or
/// `sender`, a member of the group the face is of: at the first such message and at each doubling
/// of their count (`DroppedLog::count`). The count of a group is its members' together. Nothing for
/// a face the table no longer holds.
// Cold and out of line: no message a session takes comes here.
#[cold]
#[inline(never)]
pub(super) fn tell<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<SessionZid>,
    what: Dropped,
) {
    // A message whose id names no kind is told as an error, every other drop as a warning.
    let error = what.is_error();
    let at = face.at();
    let Some(so_far) = core
        .faces
        .get_mut(at)
        .filter(|place| place.id == face.id())
        .and_then(|place| place.row.dropped.count(&what))
    else {
        return;
    };
    // A zid in the digits the log's one hexadecimal writer gives, as `{:x}` prints it.
    let mut nibbles = [b'0'; 32];
    #[cfg(feature = "group")]
    if core.faces.kind(at) == Some(FaceKind::Group) {
        let plan = group::group_row(at).and_then(|row| groups_of(&core.faces).plan(row));
        let endpoint = plan.map_or("", |plan| plan.locator().endpoint());
        #[cfg(wz_group_senders)]
        if let Some(member) = sender {
            let member = hexadecimal(zid(member.as_slice()), &mut nibbles);
            say(
                error,
                format_args!("group {endpoint}, member {member}"),
                what,
                so_far,
            );
            return;
        }
        say(error, format_args!("group {endpoint}"), what, so_far);
        return;
    }
    let Some(place) = core.faces.face(at) else {
        return;
    };
    let facts = place.facts.get();
    // Named by its peer's locator where the build keeps the link's row, as the link's end is told.
    #[cfg(feature = "connectivity")]
    if let Some(row) = facts.and_then(|facts| facts.row.as_ref()) {
        let locator = row.dst_locator(&place.up.names);
        say(error, format_args!("link to {locator}"), what, so_far);
        return;
    }
    match facts.and_then(|facts| facts.peer) {
        Some(peer) => {
            let node = hexadecimal(zid(&peer), &mut nibbles);
            say(error, format_args!("link to node {node}"), what, so_far);
        }
        // The text formatted, not a `&str` lent: a reference to one is a constant holding an address.
        None => say(error, format_args!("a link"), what, so_far),
    }
}

/// The one line of the log [`tell`] writes, `via` naming what the message came by: one body
/// whatever that was, so the formatting is linked once.
#[cold]
#[inline(never)]
fn say(error: bool, via: core::fmt::Arguments<'_>, what: Dropped, so_far: u32) {
    wz_session_core::diag_error_or_warn!(error, "{via}: {what}; {so_far} so far");
}

/// The kind `declare` declares, and how many of it the rows of face `face` refused so far: what
/// [`tell_refused`] is handed after the declaration was dispatched. None in a build that writes no
/// log, for a Declare that is no declaration of a row, and for a face the table no longer holds.
#[inline(always)]
pub(super) fn refusals<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    face: HeldFace,
    declare: LentDeclare<'_, '_, '_>,
) -> Option<(DeclKind, u32)> {
    if !DroppedLog::WRITES {
        return None;
    }
    let kind = DeclKind::named_by(&declare.view().body)?;
    let place = core
        .faces
        .get(face.at())
        .filter(|place| place.id == face.id())?;
    let peer = &place.row.peer;
    let refused = match kind {
        DeclKind::Subscriber => peer.remote_subscribers().refusals(),
        DeclKind::Queryable => peer.remote_queryables().refusals(),
        DeclKind::Token => peer.tokens().refusals(),
    };
    Some((kind, refused))
}

/// [`tell`] of `declare`, dispatched to the rows of face `face`, where they refused it: they count
/// more refusals than `before`, which [`refusals`] read ahead of the dispatch.
#[inline(always)]
pub(super) fn tell_refused<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<SessionZid>,
    declare: LentDeclare<'_, '_, '_>,
    before: Option<(DeclKind, u32)>,
) {
    let Some((kind, _)) = before else {
        return;
    };
    if refusals(core, face, declare) != before {
        tell(
            core,
            face,
            #[cfg(wz_group_senders)]
            sender,
            Dropped::Declaration(kind),
        );
    }
}

/// [`tell`] of `record`, a Response or a ResponseFinal of face `face`, where no query of the
/// session waits for an answer to its request from that face: the gets' rows are then asked in
/// vain, and drop it. Asked before the record is handed to them, so one whose key does not resolve
/// is told of too. Nothing in a build that writes no log.
#[cfg(feature = "query")]
#[inline(always)]
pub(super) fn tell_unasked<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<SessionZid>,
    record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
) {
    if !DroppedLog::WRITES {
        return;
    }
    let (request, what) = if let Some(end) = record.response_final() {
        (end.request_id, Dropped::RepliesEnd(end.request_id))
    } else if let Some(reply) = record.response() {
        (reply.request_id, Dropped::Reply(reply.request_id))
    } else {
        return;
    };
    if !core.app.tables.awaits_answer(request, face.at()) {
        tell(
            core,
            face,
            #[cfg(wz_group_senders)]
            sender,
            what,
        );
    }
}
