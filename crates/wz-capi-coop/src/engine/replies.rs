// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery of a peer's reply to the get it answers, in a session whose read steps its one
//! link itself (`direct`).
//!
//! What the Response says is read off its view where its frame lies, and in a build that answers
//! queries too that view is let go of and the reply is handed here once the read of its link's
//! input has returned (`EventSink::ask_place`). Its key is read under the session's lock (the whole
//! into its owned projection, for one the lent form does not represent); the get its id
//! names is read off the id in one look, and the tables admit it, through their key gate, to that
//! get's row (its standing, its gate, its consolidation), beginning a call of the get's callback for
//! a reply they let through. The lock is let go of, the call is made, and ended with no lock held.
//! A request id names one get's row, so a reply reaches one get at most.
//!
//! The reply's key is the frame's, a text of the face's peer, or this walk's own room's. The peer
//! is written only by the dispatch of the face's records, which the read makes one at a time and
//! which waits for this delivery; a read from a callback reads nothing; and the frame is the
//! pump's, which the read holds through the delivery (`pinned`).

use super::*;
use wz_capi_port::EngineCallbacks;

#[cfg(feature = "liveliness-get")]
use wz_session_core::declare::liveliness_get::token_reply;

/// Who sent a reply over the face it came by, as its group tells its members apart, and how the
/// reply names the get it answers: nothing in a build of no group.
#[derive(Clone, Copy)]
pub(super) struct ReplySender {
    /// The member of the group that sent it, `None` for a link's peer.
    #[cfg(wz_group_senders)]
    pub(super) sender: Option<wz_session_core::session_zid::SessionZid>,
    /// The member's node (`DirectSink::node_of`), by which what is lost of it is told apart.
    #[cfg(all(feature = "group", feature = "advanced"))]
    pub(super) node: u64,
    /// How the numbers of the requests asked of it are drawn.
    #[cfg(feature = "group")]
    pub(super) names: wz_session_core::wire_id::RequestNames,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Hand the reply of the Response `record` of face `face` lends, under `held`, to the get it
    /// answers: read where its frame lies (or into its owned projection, for one the lent form
    /// does not represent), admitted to the get's row under the lock, and handed to its callback
    /// by the call that admission began once the lock is let go of, by the one body of a get's call
    /// (`Session::call_get`), a reply reaching one get's row at most. The face is looked up once for
    /// the read and the admission (`Dispatch::reply_face`). A face the face table no longer holds,
    /// and a record that is no Response, hand nothing; a reply that cannot be read is told to its
    /// get as one lost ([`reply_unread`]).
    // Out of line, as each kind's own arm: its room stays in its own frame, so the dispatch's frame
    // holds no kind's room.
    #[inline(never)]
    pub(super) fn hand_reply(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        from: ReplySender,
        #[cfg(wz_leaves_answers)] taken: &mut Option<registry::Reserved<Abi>>,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) {
        // Named before the admission, which may hold the reply for its get's consolidation and
        // hand it out at the get's end, with what it held.
        #[cfg(feature = "link-peer")]
        let link_peer = link_peer_of(&held.0.faces, face);
        let mut room = wz_session_core::reply::ReplyRoom::default();
        let mut hand = held.0.hand();
        let Some(mut found) = hand.reply_face(face) else {
            return;
        };
        let projected;
        let mut owned;
        let mut lent = found.lend(record, &mut room);
        // Completed and handed where it was read: this frame stands under the callback, and a second
        // record of the reply would stand in it.
        let reply = 'read: {
            match &mut lent {
                // SAFETY: what the reply borrows outlives its delivery below: the frame is lent by
                // the pump the read holds through it, `room` and `lent` stay in this frame,
                // untouched, and the face's peer is neither written nor let go of while it runs
                // (`replies`).
                Ok(Some(reply)) => {
                    break 'read unsafe { super::past_the_lock(reply, record) }.record_mut()
                }
                Ok(None) => {}
                Err(wz_session_core::driver_loop::OwedToProjection) => {
                    if wz_session_core::driver_loop::OwedToProjection::BUILT {
                        projected = found.project(record);
                        if let Some(reply) = &projected {
                            owned = reply.record();
                            break 'read &mut owned;
                        }
                    }
                }
            }
            return self.reply_past(
                held,
                face,
                from,
                #[cfg(wz_leaves_answers)]
                taken,
                record,
            );
        };
        // Named as the session drew it from here on: every look at its get reads the id.
        #[cfg(feature = "group")]
        {
            reply.rid = from.names.turned(reply.rid);
        }
        #[cfg(feature = "link-peer")]
        {
            reply.link_peer = link_peer;
        }
        // Completed before the admission, which holds a reply it holds back with the stack it
        // was admitted with.
        #[cfg(feature = "pubsub-ts-stack")]
        let arrived = found.arrived_stack(reply);
        #[cfg(feature = "pubsub-ts-stack")]
        {
            reply.ts_stack = arrived.as_ref().or(reply.ts_stack);
        }
        // What is lost of a node is told apart in an extension's build alone.
        #[cfg(all(feature = "group", feature = "advanced"))]
        let node = from.node;
        #[cfg(not(all(feature = "group", feature = "advanced")))]
        let node = 0;
        let admitted = found.admit(
            #[cfg(wz_group_senders)]
            from.sender,
            node,
            reply,
            #[cfg(wz_leaves_answers)]
            taken,
        );
        if matches!(
            admitted,
            wz_session_core::session_tables::ReplyAdmitted::Refused
        ) {
            cold_path();
            super::dropped::tell(
                &mut held.0,
                face,
                #[cfg(wz_group_senders)]
                from.sender,
                wz_session_core::dropped::Dropped::ReplyKey(reply.rid),
            );
        }
        let call = admitted_call(&mut held, admitted);
        #[cfg(wz_leaves_answers)]
        self.let_go_unplaced(&mut held.0, taken);
        drop(held);
        // A read a callback makes reads nothing, so no record is handed out inside the call.
        if let Some(call) = call {
            // A reply reaches one get, and is not read here after its call.
            #[cfg(feature = "transport-shm")]
            {
                reply.last_call = true;
            }
            self.call_from_link(reply, call);
            #[cfg(test)]
            self.takes.pinned_replies.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// [`Self::hand_reply`] of one that reads no reply off the record: one on a key past the row it is
    /// composed in is handed by it again, its key said whole where the session's key arena holds it, in a
    /// build with no owned projection to read it off. Any other is told, and its get told that a reply
    /// was lost ([`reply_unread`]).
    #[cold]
    #[inline(never)]
    fn reply_past(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        from: ReplySender,
        #[cfg(wz_leaves_answers)] taken: &mut Option<registry::Reserved<Abi>>,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) {
        use registry::LongKeyRead;
        use wz_session_core::dropped::Dropped;
        let parts = record.response_key();
        let named = match &parts {
            Some(parts) if wz_session_core::wireexpr_resolve::COMPOSES_LONG_KEYS => {
                held.0.hand().long_key(face, record.sender(), parts)
            }
            _ => LongKeyRead::Short,
        };
        let mut why = Dropped::Unread;
        match named {
            LongKeyRead::Long(key) => {
                let left = self.hand_under_key(
                    held,
                    key,
                    record,
                    super::KeyedHand::new(&mut |held, named| {
                        self.hand_reply(
                            held,
                            face,
                            from,
                            #[cfg(wz_leaves_answers)]
                            &mut *taken,
                            named,
                        );
                    }),
                );
                let Some(left) = left else {
                    return;
                };
                held = left;
            }
            LongKeyRead::NoRoom { len } => why = Dropped::KeyLength(len),
            LongKeyRead::Short | LongKeyRead::Unnamed => {}
        }
        let counted =
            parts.is_some_and(|parts| self.key_unread(&mut held.0, face, record.sender(), &parts));
        if super::dropped::HEARD && !counted {
            super::dropped::tell(
                &mut held.0,
                face,
                #[cfg(wz_group_senders)]
                from.sender,
                why,
            );
        }
        reply_unread(
            held,
            face,
            #[cfg(wz_group_senders)]
            from.sender,
            #[cfg(feature = "group")]
            from.names,
            record,
        );
    }

    /// Hand the alive token `said`, claimed under `held` for the pending liveliness get
    /// `get`, asked of face `face` under `interest_id`, to that get, as a peer's reply is handed
    /// (`Self::hand_reply`): admitted to the snapshot's row under the lock, and handed to its
    /// callback by the call that admission began once the lock is let go of.
    // Out of line, as `Self::hand_peer_token` is.
    #[cfg(feature = "liveliness-get")]
    #[inline(never)]
    pub(super) fn hand_token<'s>(
        &'s self,
        mut held: LiveCore<'s, L, C, Abi>,
        face: HeldFace,
        (interest_id, get): (
            wz_session_core::wire_id::InterestId,
            wz_session_core::session_tables::PendingGetHandle,
        ),
        #[cfg(wz_leaves_answers)] taken: &mut Option<registry::Reserved<Abi>>,
        said: wz_session_core::declare::liveliness_sample::LivelinessSample<'_>,
    ) {
        let keyexpr = said.keyexpr;
        // A peer's answer says that a link took the snapshot, which the call then does not refuse: its
        // session's own tokens are handed before it, by whichever of this thread and the issue's
        // comes to each first.
        #[cfg(wz_own_snapshot)]
        if own_ahead(&held.0, get) {
            cold_path();
            self.hand_tokens(
                Some(held),
                (interest_id, get),
                None,
                false,
                #[cfg(wz_leaves_answers)]
                taken,
            );
            let Some(again) = self.live() else {
                return;
            };
            held = again;
        }
        #[cfg(wz_own_snapshot)]
        if own_answered(&held.0, (interest_id, get), face, &said) {
            return;
        }
        // A member asked for its tokens beside one that came again says them a second time.
        #[cfg(feature = "group")]
        {
            let sender = wz_session_core::wire_id::entity_sender(said.token_id);
            let node = super::group_at(&held.0.faces, face.at())
                .and_then(|group| group.node_tagged(sender));
            let said = |node| tables(&held.0.app).said_already(get, face.at(), node);
            if node.is_some_and(said) {
                return;
            }
        }
        let reply = token_reply(u64::from(interest_id), keyexpr);
        #[cfg(feature = "link-peer")]
        let reply = ReplyRef {
            link_peer: link_peer_of(&held.0.faces, face),
            ..reply
        };
        let admitted = held.0.hand().admit_token(
            get,
            (face.at(), said.token_id),
            &reply,
            #[cfg(wz_leaves_answers)]
            taken,
        );
        let call = admitted_call(&mut held, admitted);
        #[cfg(wz_leaves_answers)]
        self.let_go_unplaced(&mut held.0, taken);
        drop(held);
        if let Some(call) = call {
            self.call_from_link(&reply, call);
            #[cfg(test)]
            self.takes.pinned_replies.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Hand the snapshot `get`, asked under `interest_id`, the session's own tokens on its key it was not
    /// handed yet, then those of the peers of the faces at `places`, a token a hold, the first under
    /// `claimed` where there is one: the one body of its issue (`issue`), of the thread that read a
    /// peer's answer to it, which hands the session's own alone (no `places`), and of the one that ends the
    /// call the issue left them to (`Self::hand_tokens_left`). The session's own are handed where `places`
    /// holds the session itself. Whether all were handed: else they are left to a call that runs on
    /// another thread. A snapshot the session's own answer is handed each key once, of the tokens that
    /// stood as it was asked.
    ///
    /// Each is read as a history's is (`registry::KnownWalk`): under the session's lock its key is copied
    /// into a buffer on this stack and admitted to the snapshot's row, the lock is let go of, and the
    /// callback is called. The next is looked for past the last, so a token declared or retracted
    /// meanwhile is handed or passed over in its turn; a snapshot that ended meanwhile admits none, and a
    /// session closed meanwhile hands no more, its close ending the get. Each token answers the
    /// snapshot's Interest id as a peer's does.
    ///
    /// How far the session's own are handed is kept in the snapshot's row, so whichever threads come hand
    /// each once. The call in `taken`, a peer's answer's where one was taken for it, carries them first
    /// and is left there, so nothing comes between. Where a call of the get runs on another thread, each
    /// waits in a place of its own, as an answer does. With no room for one the walk stays before it, and
    /// none is let go of: the issue leaves them to the end of that call where it is the one that stops
    /// (`SessionTables::leave_tokens`).
    ///
    /// The peers' are all handed in one call of the get, begun where none runs
    /// (`SessionTables::begin_tokens`) or gone on with from the session's own, and left in `taken` for the
    /// caller to end. Nobody else hands any while it stands, so how far they are handed is this walk's
    /// alone and no row of the get keeps it.
    // Out of line, so the key's buffer lies in no frame of an answer that finds none of them ahead.
    #[cfg(feature = "liveliness-get")]
    #[inline(never)]
    pub(super) fn hand_tokens<'s>(
        &'s self,
        mut claimed: Option<LiveCore<'s, L, C, Abi>>,
        (interest_id, get): (
            wz_session_core::wire_id::InterestId,
            wz_session_core::session_tables::PendingGetHandle,
        ),
        places: Option<&registry::LinkLegs>,
        #[cfg_attr(
            not(any(all(wz_leaves_answers, wz_own_snapshot), all(test, feature = "std"))),
            allow(unused_variables)
        )]
        issue: bool,
        #[cfg(wz_leaves_answers)] taken: &mut Option<registry::Reserved<Abi>>,
    ) -> bool {
        #[cfg(wz_leaves_answers)]
        use wz_session_core::session_tables::{AnswerPlace, Reserved};
        let faces = places.unwrap_or(&registry::LinkLegs::NONE);
        let mut walk = registry::KnownWalk::new();
        #[cfg(wz_own_snapshot)]
        if places.is_some() && !faces.contains(registry::LOCAL_PLACE) {
            walk.own_from(None);
        }
        #[cfg(wz_leaves_answers)]
        let mut begun = false;
        while let Some(mut held) = claimed.take().or_else(|| self.live()) {
            let core = &mut held.0;
            let keys = LentKeys::from(core.keys);
            #[cfg(wz_own_snapshot)]
            let own = walk.reads_own();
            #[cfg(not(wz_own_snapshot))]
            let own = false;
            #[cfg(wz_leaves_answers)]
            if !own && !begun {
                begun = true;
                if taken.is_none() {
                    match tables_mut(&mut core.app).begin_tokens(get) {
                        AnswerPlace::Taken(call) => *taken = Some(call),
                        AnswerPlace::Unneeded => return true,
                        AnswerPlace::Full => return false,
                    }
                }
            }
            if !walk.step_snapshot(&core.app, &core.faces, &keys, (interest_id, get), faces) {
                let left = match own {
                    #[cfg(wz_own_snapshot)]
                    true => tables_mut(&mut core.app).own_tokens_over(get, registry::LOCAL_PLACE),
                    #[cfg(wz_leaves_answers)]
                    false => tables_mut(&mut core.app).left_tokens_over(get, faces.words()),
                    // The session's own answer none where the build's snapshots ask it for none, and
                    // none are left to a later call where no other thread's may run.
                    #[cfg(not(all(wz_own_snapshot, wz_leaves_answers)))]
                    _ => None,
                };
                if left == Some(wz_session_core::session_tables::LegEnded::Over) {
                    let ended = self.ended_gets(core);
                    drop(held);
                    self.end_gets(ended);
                }
                #[cfg(wz_own_snapshot)]
                if own && places.is_some() {
                    walk.own_from(None);
                    continue;
                }
                return true;
            }
            #[cfg(all(wz_leaves_answers, wz_own_snapshot))]
            let mut apart = None;
            #[cfg(all(wz_leaves_answers, wz_own_snapshot))]
            let place = if own && !matches!(taken, Some(Reserved::Call(_))) {
                let bytes = walk.key().len();
                match tables_mut(&mut core.app).place_answer(
                    get,
                    wz_session_core::session_tables::GetKind::Snapshot,
                    registry::LOCAL_PLACE,
                    bytes,
                    wz_session_core::answer_line::Turn::ALONE,
                ) {
                    AnswerPlace::Taken(place) => apart = Some(place),
                    AnswerPlace::Unneeded => {}
                    AnswerPlace::Full => {
                        if issue {
                            tables_mut(&mut core.app).leave_tokens(get);
                        }
                        walk.let_go(&keys);
                        return false;
                    }
                }
                &mut apart
            } else {
                &mut *taken
            };
            #[cfg(all(wz_leaves_answers, not(wz_own_snapshot)))]
            let place = &mut *taken;
            #[cfg(wz_own_snapshot)]
            if own {
                tables_mut(&mut core.app).answer_by_own_tokens(get, walk.own_past());
            }
            let reply = token_reply(u64::from(interest_id), walk.key());
            let admitted = core.hand().admit_known_token(
                get,
                walk.at(),
                &reply,
                #[cfg(wz_leaves_answers)]
                place,
            );
            let call = admitted_call(&mut held, admitted);
            #[cfg(all(wz_leaves_answers, wz_own_snapshot))]
            if own {
                self.let_go_unplaced(&mut held.0, place);
            }
            drop(held);
            if let Some(call) = call {
                #[cfg(not(wz_leaves_answers))]
                self.call_get(pinned::GetHand::Reply(&reply, call));
                #[cfg(wz_leaves_answers)]
                {
                    *place = self
                        .hand_get(pinned::GetHand::Reply(&reply, call))
                        .map(|call| Reserved::Call(call.begun()));
                }
            }
            #[cfg(all(wz_leaves_answers, wz_own_snapshot))]
            if own && apart.is_some() {
                if taken.is_none() {
                    *taken = apart;
                } else {
                    self.let_go_unused(&mut apart);
                }
            }
            #[cfg(all(test, feature = "std"))]
            if issue {
                if let Some(run) = self.takes.mid_known_tokens.take() {
                    run();
                }
            }
        }
        true
    }

    /// End the call `taken` carries once the tokens it was kept for are handed (`Self::hand_tokens`), if it
    /// does: what waited for it meanwhile is handed here, or, where `walked`, is the next of the walk of
    /// what waits that the tokens were handed in.
    #[cfg(all(feature = "liveliness-get", wz_leaves_answers))]
    #[inline(never)]
    pub(super) fn end_kept_call(&self, taken: Option<registry::Reserved<Abi>>, walked: bool) {
        if let Some(wz_session_core::session_tables::Reserved::Call(call)) = taken {
            let end = GetCall::<Abi>::new(call).end();
            if !walked || !matches!(end, CallEnd::Again) {
                self.get_call_ended(end);
            }
        }
    }
}

/// The call the get's row began for an answer it `admitted` under `held`, a peer's or a token the
/// session knows: none for one it lost for want of room to wait in, which is counted among those let
/// go of. The log is told of it, with the limit, where it found none (`HeldReplies::queue`).
#[inline(always)]
pub(super) fn admitted_call<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    held: &mut LiveCore<'_, L, C, Abi>,
    admitted: wz_session_core::session_tables::ReplyAdmitted<GetCall<Abi>>,
) -> Option<GetCall<Abi>> {
    if matches!(
        admitted,
        wz_session_core::session_tables::ReplyAdmitted::Lost
    ) {
        cold_path();
        super::dropped::count(&mut held.0);
    }
    admitted.call()
}

/// Tell the get the Response `record` of face `face` answers, under `held`, that a reply to it was
/// lost: one on a key the session holds no key of the id of, or of a body the build does not read.
/// Nothing else tells its caller, which reads the get's end as the end of a whole answer.
// Cold and out of line: no reply a session reads comes here.
#[cold]
#[inline(never)]
fn reply_unread<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    mut held: LiveCore<'_, L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<wz_session_core::session_zid::SessionZid>,
    #[cfg(feature = "group")] names: wz_session_core::wire_id::RequestNames,
    record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
) {
    let Some(request) = record.response_id() else {
        return;
    };
    #[cfg(feature = "group")]
    let request = names.turned(request);
    #[cfg(wz_group_senders)]
    let member = sender.as_ref().map(|zid| zid.as_slice());
    #[cfg(not(wz_group_senders))]
    let member = None;
    if let Some(get) = wz_session_core::session_tables::get_of_request(request) {
        tables_mut(&mut held.0.app).lose_reply(
            get,
            wz_session_core::session_tables::GetKind::Query,
            face.at(),
            member,
        );
    }
}

/// Whether a token of the session's own answered the snapshot `get`, asked under `interest_id`, on
/// the key `said`, one of the peer of face `face`, now answers it on, so that a session told each token
/// (`LivelinessToSelf::EachToken`) hands its get the key once. Asked once every one of the session's own
/// was handed (`Session::hand_tokens`): while some are ahead the peer's is handed, as the one on its
/// key may be retracted before it is read. A session told of keys is handed the peer's
/// whatever it holds itself, as upstream notes no token told to an interest in the current ones
/// alone (`zenoh/src/net/routing/hat/broker/interests.rs` @
/// `let id = if interest.mode.is_future() {`).
#[cfg(wz_own_snapshot)]
fn own_answered<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    (interest_id, get): (
        wz_session_core::wire_id::InterestId,
        wz_session_core::session_tables::PendingGetHandle,
    ),
    face: HeldFace,
    said: &wz_session_core::declare::liveliness_sample::LivelinessSample<'_>,
) -> bool {
    !tables(&core.app).tokens().is_empty()
        && core.engine.config.liveliness_to_self == Some(LivelinessToSelf::EachToken)
        && tables(&core.app)
            .kept_pending_get(get)
            .is_some_and(|row| row.own_tokens_handed())
        && {
            let held = core.faces.get(face.at()).and_then(|place| {
                let tokens = place.row.peer.tokens();
                tokens.known_token(said.token_id, said.keyexpr)
            });
            registry::own_token_stood(
                &core.app,
                &LentKeys::from(core.keys),
                interest_id,
                (held, said.keyexpr),
            )
        }
}

/// Whether some of the session's own tokens are still to be handed to the snapshot `get` where a peer's
/// answer comes after them: a session told each token (`LivelinessToSelf::EachToken`).
#[cfg(wz_own_snapshot)]
fn own_ahead<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    get: wz_session_core::session_tables::PendingGetHandle,
) -> bool {
    core.engine.config.liveliness_to_self == Some(LivelinessToSelf::EachToken)
        && tables(&core.app)
            .kept_pending_get(get)
            .is_some_and(|row| row.own_tokens_ahead().is_some())
}
