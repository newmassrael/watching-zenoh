// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages an operation sends of its own ([`OwnMsg`]): a closed list, so the write that
//! carries one to its link (`Session::write_plan`) reads which it is as data and calls its body by
//! name. No table of a message's calls is kept in the image where every such write takes the list.

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::ClockSource;

#[cfg(feature = "queryable")]
use core::cell::Cell;
#[cfg(feature = "queryable")]
use wz_session_core::query_sink::ReplyError;
#[cfg(feature = "queryable")]
use wz_session_core::reply_stage::ReplyParts;

#[cfg(any(feature = "paced-window", all(wz_path_tasks, not(wz_plans))))]
use super::keep_alive_judge::OnLease;
#[cfg(feature = "paced-window")]
use super::lease_turn::OnPaced;
#[cfg(feature = "queryable")]
use super::query;
use super::replay::SendTo;
use super::{CoopLinks, LinkActions, Session, SinkOf};

/// The operation's own message, which its caller hands the write of its legs
/// (`Session::planned_with`, `Session::write_at_query_place`).
pub(super) enum OwnMsg<'a, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// One reply of an answer (`Session::send_reply`).
    #[cfg(feature = "queryable")]
    Reply(&'a AnswerReply<'a, L, C, Abi>),
    /// The end of one turn of an answer (`Session::end_answer`).
    #[cfg(feature = "queryable")]
    End(&'a AnswerEnd<'a, L, C, Abi>),
    /// The judge of the keep-alives a turn beside the read sends.
    #[cfg(any(feature = "paced-window", all(wz_path_tasks, not(wz_plans))))]
    Lease(&'a OnLease),
    /// A turn of the windows the session's senders pace.
    #[cfg(feature = "paced-window")]
    Paced(&'a OnPaced<'a>),
    /// A keep-alive the program asks for on every link ([`Self::KEEP_ALIVE`]).
    KeepAlive(core::marker::PhantomData<&'a Session<L, C, Abi>>),
    /// The request of a get, where it is told the faces by the take that decides it and not
    /// written after that take; and what a test does under a query's place.
    #[cfg(any(
        all(feature = "query", not(wz_request_after_take)),
        all(
            test,
            feature = "std",
            feature = "queryable",
            feature = "query-replies-with-final",
            any(feature = "threads", feature = "listen", feature = "group")
        )
    ))]
    Through(&'a dyn SendTo<C, SinkOf<L>>),
}

impl<L, C, Abi> OwnMsg<'_, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// The keep-alive of a program that asks for one.
    pub(super) const KEEP_ALIVE: Self = Self::KeepAlive(core::marker::PhantomData);
}

#[cfg(all(wz_owes_answers, wz_plans))]
impl<L, C, Abi> OwnMsg<'_, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// The write of the message passed over the link of `actions`, which what goes first there
    /// left no room (`Session::write_leg_on`): a reply is kept for the link where its writer does
    /// not come back with it (`gives_up`), and a turn's end lets go of the replies the turn held.
    pub(super) fn passed_over(&self, actions: &LinkActions<C, SinkOf<L>>, gives_up: bool) {
        match self {
            Self::Reply(reply) if gives_up => reply.keep(actions),
            Self::End(end) => end.release(actions),
            _ => {}
        }
    }
}

impl<L, C, Abi> SendTo<C, SinkOf<L>> for OwnMsg<'_, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    fn send_to(&self, actions: &LinkActions<C, SinkOf<L>>) -> bool {
        match self {
            // An answer's refusal is its own to keep, and not the face's.
            #[cfg(feature = "queryable")]
            Self::Reply(reply) => {
                reply.on_link(actions);
                true
            }
            #[cfg(feature = "queryable")]
            Self::End(end) => {
                end.on_link(actions);
                true
            }
            #[cfg(any(feature = "paced-window", all(wz_path_tasks, not(wz_plans))))]
            Self::Lease(lease) => lease.send_to(actions),
            #[cfg(feature = "paced-window")]
            Self::Paced(paced) => paced.send_to(actions),
            Self::KeepAlive(_) => actions
                .send_keep_alive(&mut wz_session_core::driver_loop::Unread)
                .is_ok(),
            #[cfg(any(
                all(feature = "query", not(wz_request_after_take)),
                all(
                    test,
                    feature = "std",
                    feature = "queryable",
                    feature = "query-replies-with-final",
                    any(feature = "threads", feature = "listen", feature = "group")
                )
            ))]
            Self::Through(send) => send.send_to(actions),
        }
    }

    #[cfg(all(feature = "query", not(wz_request_after_take)))]
    fn told(&self, at: usize, took: bool) {
        if let Self::Through(send) = self {
            send.told(at, took);
        }
    }

    #[cfg(all(feature = "query", not(wz_request_after_take)))]
    fn to_face(&self, at: usize) -> bool {
        match self {
            Self::Through(send) => send.to_face(at),
            _ => false,
        }
    }

    #[cfg(all(
        feature = "query",
        not(wz_request_after_take),
        any(wz_plans, wz_request_passes)
    ))]
    fn told_no_link(&self, at: usize) {
        if let Self::Through(send) = self {
            send.told_no_link(at);
        }
    }

    #[cfg(wz_request_planned)]
    fn on_wait(&self, no_room: &super::DroppedOn) {
        if let Self::Through(send) = self {
            send.on_wait(no_room);
        }
    }

    #[cfg(all(feature = "group", feature = "queryable"))]
    fn answer_group(&self, push: &super::group::GroupTx<SinkOf<L>, C>) {
        match self {
            Self::Reply(reply) => reply.on_group(push),
            Self::End(end) => end.on_group(push),
            _ => {}
        }
    }
}

/// One reply of an answer, as its queryable makes it, for the link or the group its query came by:
/// its parts are the caller's, written there as they lie.
#[cfg(feature = "queryable")]
pub(super) struct AnswerReply<'a, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    pub(super) session: &'a Session<L, C, Abi>,
    pub(super) answer: &'a query::Answer,
    pub(super) parts: &'a ReplyParts<'a>,
    /// What the reply came to: sent or kept for its link, or why it is refused to its caller, past
    /// the session's bound, no room for it, or its own bytes unwritable and no Err in its place
    /// (`unwritable-reply`), which zenoh-pico's reply answers as its failed send. `None` until a
    /// write says it, so a reply no write reached is told as none that went (`Self::told`).
    pub(super) went: Cell<Option<Result<(), ReplyError>>>,
    /// Whether the reply is kept for its link where the link has no room
    /// (`Session::reply_behind_owed`).
    #[cfg(wz_owes_answers)]
    pub(super) reads: bool,
    /// Whether no write of it was made yet. A reply after one its program was told went and that
    /// was lost is refused: the first write reads the loss as the reply read its row
    /// (`RowAnswer::short`), and a write again, on a later pass, reads it again.
    #[cfg(wz_owes_answers)]
    pub(super) first: Cell<bool>,
    /// Whether the last write of it found no room, and no place to hold it (`Self::lacked`).
    #[cfg(wz_owes_answers)]
    pub(super) lacks: Cell<bool>,
    /// Whether its link's own send refused it, and says what became of it.
    #[cfg(all(wz_owes_answers, feature = "link-facts"))]
    pub(super) counted: Cell<bool>,
    /// Whether its maker waits for the room, in its link's line (`Session::reply_lacks_room`).
    #[cfg(wz_replies_in_line)]
    pub(super) waits: Cell<bool>,
    /// Whether the wait its maker makes for the room is spent, which the write then made settles as any
    /// other's.
    #[cfg(wz_replies_wait)]
    pub(super) spent: Cell<bool>,
    /// The session's bound on a reply's payload, read as its place was: a group is sent the replies
    /// after it that are within it (`GroupTx::replies`).
    #[cfg(wz_replies_together)]
    pub(super) most: Cell<Option<wz_session_core::limit_binding::Quota>>,
    /// What the turn of a paced session's group has left for it and the replies after it
    /// (`Replays::replies_left`), read as its place was: none for one that waits for the next. `None` for
    /// one no turn holds.
    #[cfg(wz_replies_paced)]
    pub(super) turn: Cell<Option<usize>>,
    /// How many replies a group was sent by it.
    #[cfg(wz_replies_paced)]
    pub(super) sent: Cell<usize>,
}

#[cfg(feature = "queryable")]
impl<L, C, Abi> AnswerReply<'_, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// What its caller is told: a reply no write reached, its session closed or its link gone or
    /// past its wait, is refused as one its link did not take, as zenoh-pico's is
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`).
    pub(super) fn told(&self) -> Result<(), ReplyError> {
        self.went.take().unwrap_or(Err(ReplyError::NoRoom))
    }

    /// The query it answers, as what its link owes names one.
    #[cfg(wz_owes_answers)]
    fn query(&self) -> wz_session_core::query_plane::UnsentFinal {
        let answer = self.answer;
        wz_session_core::query_plane::UnsentFinal::of(
            answer.generation,
            answer.rid,
            answer.at,
            answer.qos,
        )
    }

    /// Whether its query fell short of a reply its program was told went.
    #[cfg(wz_owes_answers)]
    fn is_short(&self) -> bool {
        if self.first.replace(false) {
            return self.answer.short;
        }
        let to = self.query();
        self.session.plane.with_holds(|holds| holds.is_short(&to))
    }

    /// Hold it for the link of `actions`, written as `sent` says (`Session::hold_reply`).
    #[cfg(wz_owes_answers)]
    pub(super) fn hold(
        &self,
        actions: &LinkActions<C, SinkOf<L>>,
        to: wz_session_core::query_plane::UnsentFinal,
        sent: wz_session_core::session_actions::SentReply,
    ) -> Result<(), ReplyError> {
        let held = self.session.hold_reply(actions, to, self.parts, sent);
        self.lacks.set(held == Err(ReplyError::NoRoom));
        held
    }

    /// Whether the writes made of it, none of which found its link or its session gone, left it for
    /// want of room: no place held it, the declarations its link is owed left before it alone, or its
    /// wait was spent.
    #[cfg(wz_owes_answers)]
    pub(super) fn lacked(&self) -> bool {
        #[cfg(wz_replies_wait)]
        let spent = self.spent.get() && self.went.get() == Some(Err(ReplyError::NoRoom));
        #[cfg(not(wz_replies_wait))]
        let spent = false;
        self.lacks.get() || self.went.get().is_none() || spent
    }

    /// The name of its sends, whose link keeps a chain of it cut for want of room until it is sent
    /// again: off the store that holds it for the link (`Session::write_owed`), by the program that asks
    /// for the room, or in the wait it is made in. `None` for one the sends of
    /// the calling thread are named for (`Session::chain_sender`).
    #[cfg(wz_owes_answers)]
    pub(super) fn sender(&self) -> Option<u64> {
        self.reads
            .then(|| self.session.answer_sender(self.answer.rid))
    }

    /// Keep it for the link of `actions`, which a write by a sender that does not come back
    /// passed over: behind what the link is owed, as one the link had no room for is kept.
    #[cfg(all(wz_owes_answers, wz_plans))]
    fn keep(&self, actions: &LinkActions<C, SinkOf<L>>) {
        let kept = if self.is_short() {
            Err(ReplyError::NoRoom)
        } else {
            let to = self.query();
            let sent = wz_session_core::session_actions::SentReply::Own;
            self.hold(actions, to, sent)
        };
        self.went.set(Some(kept));
    }

    /// Write it over `actions`, the link its query came by.
    fn on_link(&self, actions: &LinkActions<C, SinkOf<L>>) {
        #[cfg(not(wz_owes_answers))]
        let answer = self.answer;
        // Held from the turn's first reply on. One the link had no room for is written again by the
        // write's next pass once it has (`Session::answer_after_take`): the hold an earlier try
        // raised stands, and is not raised twice.
        let raised = &self.answer.raised;
        if !raised.get() {
            raised.set(actions.hold_replies());
        }
        #[cfg(all(wz_owes_answers, feature = "link-facts"))]
        self.counted.set(false);
        #[cfg(wz_owes_answers)]
        let went = if self.is_short() {
            Err(ReplyError::NoRoom)
        } else {
            self.session.reply_behind_owed(actions, self.query(), self)
        };
        // A reply after one told as sent was lost, or past what its program gave up, is refused, as
        // the answer is not whole any more.
        #[cfg(wz_holds_in_call)]
        let whole = !answer.short && !actions.replies_lost();
        #[cfg(all(not(any(wz_owes_answers, wz_holds_in_call)), feature = "replay-cache"))]
        let whole = !answer.short;
        #[cfg(not(any(wz_owes_answers, wz_holds_in_call, feature = "replay-cache")))]
        let whole = true;
        #[cfg(not(wz_owes_answers))]
        let went = if whole {
            actions.send_reply_or_err(self.parts).map(|_| ())
        } else {
            Err(ReplyError::NoRoom)
        };
        #[cfg(wz_holds_in_call)]
        if went.is_ok() {
            self.session
                .plane
                .with_holds(|holds| holds.joined_held(answer.generation, answer.rid));
        }
        #[cfg(not(any(wz_owes_answers, wz_holds_in_call)))]
        let _ = (self.session, answer);
        self.went.set(Some(went));
    }

    /// Write it through `push`, the send part of the group its query came in on, under the group's
    /// row's send place. A group holds no reply back for its Final.
    #[cfg(feature = "group")]
    fn on_group(&self, push: &super::group::GroupTx<SinkOf<L>, C>) {
        // Those after a reply its query was refused go one by one, as each may be the one refused
        // (`Session::judge_reply`).
        #[cfg(wz_replies_together)]
        if let (Some(most), false) = (self.most.get(), self.answer.refused) {
            let admits = |next: &ReplyParts<'_>| super::reply_within(most, next).is_ok();
            #[cfg(wz_replies_paced)]
            let turn = self.turn.get().unwrap_or(usize::MAX);
            #[cfg(not(wz_replies_paced))]
            let turn = usize::MAX;
            if let Some(went) = push.replies(self.parts, turn, &admits) {
                #[cfg(wz_replies_paced)]
                self.sent.set(went.unwrap_or(0));
                self.went.set(Some(went.map(|_| ())));
                return;
            }
        }
        #[cfg(wz_replies_paced)]
        self.sent.set(1);
        self.went.set(Some(push.reply(self.parts)));
    }
}

/// The end of one turn of an answer: the Final joins the frame the turn's replies were held in, and
/// the hold the turn raised is let go of after it, so the replies and the Final leave in one send.
#[cfg(feature = "queryable")]
pub(super) struct AnswerEnd<'a, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    pub(super) session: &'a Session<L, C, Abi>,
    pub(super) generation: u64,
    /// Whether the turn holds the link's replies.
    pub(super) replies: bool,
    /// The place the Final goes to, once the decision found it due.
    #[cfg(wz_owes_answers)]
    pub(super) owed_at: Cell<Option<usize>>,
    /// Whether the hold was let go of: by the first try, so the replies it held leave, and only
    /// once. A leg the link had no room for is written again by the write's next pass once it has
    /// (`Session::answer_after_take`).
    #[cfg(wz_owes_answers)]
    pub(super) released: Cell<bool>,
    /// Whether the link took the Final, sent as whatever else its place is owed is
    /// (`Session::write_owed`): one the link had no room for stays in its query's row to be sent
    /// again (`Session::send_answers_owed`), so no requester waits out its get for a Final a full
    /// link dropped.
    #[cfg(wz_owes_answers)]
    pub(super) took: Cell<bool>,
    #[cfg(not(wz_owes_answers))]
    pub(super) rid: wz_session_core::wire_id::RequestId,
    /// The QoS of the Final the decision found due, until it is sent.
    #[cfg(not(wz_owes_answers))]
    pub(super) owes: Cell<Option<wz_session_core::sample::QosLevel>>,
    /// Whether the query was refused, so its requester is told why before the Final
    /// (`ReplyParts::refusal`).
    #[cfg(not(wz_owes_answers))]
    pub(super) refusal: bool,
    /// Whether its answer was cut short, read before its row goes with its Final, so its requester
    /// is told so before the Final (`ReplyParts::cut`).
    #[cfg(not(wz_owes_answers))]
    pub(super) short: Cell<bool>,
    /// Whether a reply of the query waits in the hold, read before its row goes with its Final.
    #[cfg(wz_holds_in_call)]
    pub(super) held: Cell<bool>,
}

#[cfg(all(feature = "queryable", wz_owes_answers))]
impl<L, C, Abi> AnswerEnd<'_, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// End the turn over `actions`, the link its query came by.
    fn on_link(&self, actions: &LinkActions<C, SinkOf<L>>) {
        self.final_on(super::direct::OwedOn::Link(actions), actions.room_ask());
        self.release(actions);
    }

    /// Let go of the hold on the replies of the link of `actions`, once.
    fn release(&self, actions: &LinkActions<C, SinkOf<L>>) {
        if !self.released.replace(true) {
            actions.release_replies(self.replies);
        }
    }

    /// End it through `push`, the send part of the group its query came in on, under the group's
    /// row's send place: its Final offered once and left in its row for the next walk where the
    /// socket has no room, as a link's is.
    #[cfg(feature = "group")]
    fn on_group(&self, push: &super::group::GroupTx<SinkOf<L>, C>) {
        self.final_on(
            super::direct::OwedOn::Group(push),
            wz_session_core::session_actions::RoomAsk::Tries,
        );
    }

    /// The Final due, on what its place holds.
    fn final_on(
        &self,
        on: super::direct::OwedOn<'_, L, C>,
        ask: wz_session_core::session_actions::RoomAsk,
    ) {
        if let Some(at) = self.owed_at.get() {
            let once = wz_session_core::session_actions::RoomAsk::Tries;
            // Where its writer waits for no room the read sends it, in the turn of what the link is owed.
            #[cfg(wz_replies_in_line)]
            let yields = !cfg!(wz_plans) || self.session.waits_for_no_room_rarely();
            let of_link = |of: &wz_session_core::query_plane::UnsentFinal| {
                #[cfg(wz_replies_in_line)]
                if yields && self.session.rooms.line_goes_first(at) {
                    return None;
                }
                of.is_of(self.generation).then_some(true)
            };
            // Another link's is passed over, so none is found gone here.
            let gone = super::direct::Gone::default();
            self.took.set(self.session.write_owed(
                at,
                Some(on),
                (ask, once),
                super::owed::WalkBy::End,
                &of_link,
                &gone,
            ));
        }
    }
}

#[cfg(all(feature = "queryable", not(wz_owes_answers)))]
impl<L, C, Abi> AnswerEnd<'_, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// The Err the Final of `qos` leaves behind, for a query refused or an answer cut short.
    fn err_first(&self, qos: wz_session_core::sample::QosLevel) -> Option<ReplyParts<'static>> {
        if self.short.get() {
            return ReplyParts::cut(self.rid, qos);
        }
        self.refusal
            .then(|| ReplyParts::refusal(self.rid, qos))
            .flatten()
    }

    /// The Final of the query, taken: a node that waits for its end is told whether it left behind
    /// the whole answer.
    fn final_left(&self) {
        #[cfg(feature = "replay-cache")]
        if !self.short.get() {
            self.session
                .answered
                .went_whole(&|row| (row.generation, row.rid) == (self.generation, self.rid));
        }
    }

    /// End the turn over `actions`, the link its query came by.
    fn on_link(&self, actions: &LinkActions<C, SinkOf<L>>) {
        let mut left = false;
        if let Some(qos) = self.owes.take() {
            #[cfg(wz_holds_in_call)]
            if self.held.get() && actions.replies_lost() {
                self.short.set(true);
            }
            let err = self.err_first(qos);
            // An Err the link did not take, and a cut no Err can tell, leaves no Final to be read
            // as the end of the whole.
            let told = match &err {
                Some(err) => actions.send_reply_or_err(err) != Err(ReplyError::NoRoom),
                None => !self.short.get(),
            };
            left = told && actions.send_final(self.rid, qos).is_ok();
        }
        // The Final may have joined the frame the hold's end lets go of.
        let _lost = actions.release_replies(self.replies);
        if left && !_lost {
            self.final_left();
        }
        #[cfg(wz_holds_in_call)]
        if self.replies {
            self.session
                .plane
                .with_holds(|holds| holds.end_held(self.generation, _lost));
        }
        #[cfg(not(wz_holds_in_call))]
        let _ = (self.session, self.generation);
    }

    /// End it through `push`, the send part of the group its query came in on.
    #[cfg(feature = "group")]
    fn on_group(&self, push: &super::group::GroupTx<SinkOf<L>, C>) {
        if let Some(qos) = self.owes.take() {
            let err = self.err_first(qos);
            if let Some(err) = &err {
                let _ = push.reply(err);
            }
            if err.is_some() || !self.short.get() {
                push.last_reply(self.rid, qos);
                self.final_left();
            }
        }
    }
}
