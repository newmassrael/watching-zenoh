// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The requesting end of a query on the cooperative engine: a get is a row of the session's
//! tables (`PendingGetRow`: its request id, gate, consolidation, legs, deadline and end), and its
//! callback that row's record ([`ReplyRow`]), whose life is the row's latch (P11), as a
//! subscriber's is. A reply let through to the get is handed to the callback by a call begun on the
//! latch under the session's lock and made after it ([`GetCall`]); the call that ends last of a get
//! retired while it ran lets its row go where it lies (`SessionTables::release_get_over`).
//!
//! A get ends in one of two ways, and its calls tell them apart. Ended by its answer or its
//! deadline, it still hands what it held back and its timeout, by the hand-out that took its row
//! out of the tables, from the row in hand. Cancelled by its asker, or by the session's close, it
//! hands nothing more: a call begun before the cancellation and made after it hands nothing, and
//! the cancellation returns only once no call of it runs, as zenoh and zenoh-pico end a get's
//! delivery when its asker undeclares it.

use wz_capi_port::cancellation::TokenLink;
use wz_capi_port::{EngineCallbacks, GetOutcome, PortReply};
use wz_session_core::reply_sink::ReplyRef;

use crate::atomic::{AtomicBool, Ordering};

use super::RowRecord;
use wz_session_core::row_callback::RowCall;

/// What a get's callback is shown beside what it is handed, and the one end of the get its calls
/// read: whether a reply keeps its timestamp (`entity-timestamp-opt-in`, read once as the get is
/// asked), whether it was cancelled, and the link of a get its caller asked under a token, which
/// names the get's row as it is registered. The tables' row says whether the get stands or how its
/// answer or its deadline ended it (`GetEnd`); a cancellation retires the row at once, so what a
/// call made after it reads is kept here, where the call finds it.
pub(crate) struct GetShown {
    /// Whether a reply is handed with its timestamp.
    expose: bool,
    /// Set, with the session held, before a cancellation retires the row; read by each call as
    /// it is made, with no lock held.
    cancelled: AtomicBool,
    /// The engine's hold of the place of the column that owns the get
    /// ([`PortReply::owned_context`]), let go of with the row, after the callback, whose drop is the
    /// get's end.
    #[cfg(feature = "advanced")]
    _hold: Option<wz_capi_port::column::ColumnHold>,
    /// The get's registration on the token its caller asked it under
    /// (`wz_capi_port::SessionApi::issue_get`), registered once the row lies where it stays, before the
    /// get's first leg is asked; let go of after the callback, so a cancel waiting on it returns
    /// after the callback's drop. None for a get of no token.
    link: Option<TokenLink>,
    /// What completes the timestamp stack of each reply as it is admitted, ahead of the
    /// consolidation that may hold it, when the get's options state it.
    #[cfg(feature = "pubsub-ts-stack")]
    arrival: Option<wz_session_core::reply_sink::ReplyArrival>,
}

impl GetShown {
    /// A get not cancelled, its replies handed with their timestamps when `expose`.
    pub(crate) fn new(expose: bool) -> Self {
        Self {
            expose,
            cancelled: AtomicBool::new(false),
            #[cfg(feature = "advanced")]
            _hold: None,
            link: None,
            #[cfg(feature = "pubsub-ts-stack")]
            arrival: None,
        }
    }

    /// The get shown so, with a link for its token when `cancellable`, which the get's issue
    /// registers once the row lies where it stays (`Session::ask_legs`).
    pub(crate) fn linked(self, cancellable: bool) -> Self {
        Self {
            link: cancellable.then(TokenLink::new),
            ..self
        }
    }

    /// The get's link, where its row lies.
    pub(crate) fn link(&self) -> Option<&TokenLink> {
        self.link.as_ref()
    }

    /// The get shown so, its replies' stacks completed by `arrival` as each is admitted.
    #[cfg(feature = "pubsub-ts-stack")]
    pub(crate) fn arriving(
        self,
        arrival: Option<wz_session_core::reply_sink::ReplyArrival>,
    ) -> Self {
        Self { arrival, ..self }
    }

    /// What completes the stack of each of the get's replies as it is admitted, if anything.
    #[cfg(feature = "pubsub-ts-stack")]
    pub(crate) fn arrival(&self) -> Option<&wz_session_core::reply_sink::ReplyArrival> {
        self.arrival.as_ref()
    }

    /// The get shown so, holding the place of the column that owns it while its row stands.
    #[cfg(feature = "advanced")]
    pub(crate) fn holding(self, hold: Option<wz_capi_port::column::ColumnHold>) -> Self {
        Self {
            _hold: hold,
            ..self
        }
    }
}

impl super::RowShown for GetShown {
    /// The link leaves its token's list as the row is retired, where it lies: the tables move the
    /// retired row out of its slot to let it go, and a token reaches a listed link where it lies.
    /// The token still counts the link until the row is let go of, after its callback.
    fn retired(&self) {
        if let Some(link) = &self.link {
            link.leave_token();
        }
    }
}

/// A get of the session's own as its row in the tables holds it: the program's callback and what
/// it is shown. A get keeps no key of the ABI's (its gate is the tables' copy), so its row keeps
/// no anchor.
pub(crate) type ReplyRow<Abi> =
    RowRecord<<Abi as wz_session_core::callbacks::AbiCallbacks>::Reply, GetShown, ()>;

impl<R: PortReply> RowRecord<R, GetShown, ()> {
    /// A get handing its replies to `callback`, shown `shown`.
    pub(crate) fn for_get(callback: R, shown: GetShown) -> Self {
        Self {
            _anchor: (),
            sink: callback,
            shown,
        }
    }

    /// Hand `reply` to the get's callback, told to leave its timestamp out unless the get shows
    /// it, unless the get was cancelled since: what the one hand-out makes of a call begun on the
    /// row, and of the row of an ended get it took out of the tables (`Session::call_pinned`). A
    /// call begun before an end by answer or by deadline still hands it, and the callback is
    /// dropped only once the last call ended.
    pub(crate) fn hand(&self, reply: &ReplyRef<'_>) {
        if self.shown.cancelled.load(Ordering::Acquire) {
            return;
        }
        self.sink.hand(reply, self.shown.expose);
    }

    /// Mark the get cancelled, with the session held, before its row is retired: no call of its
    /// callback hands anything from here, whenever it was begun.
    pub(crate) fn cancel(&self) {
        self.shown.cancelled.store(true, Ordering::Release);
    }

    /// Refuse the get, with the session held, in the hold that decides the call answers an error:
    /// no call of its callback hands anything from here, and its callback is told it was refused
    /// whatever end its retirement notes after (`PortReply::refuse`).
    pub(crate) fn refuse(&self) {
        self.cancel();
        self.sink.refuse();
    }

    /// Tell the get's callback how the get ended, with the session held, as its row is retired.
    pub(crate) fn end_as(&self, end: GetOutcome) {
        self.sink.note_end(end);
    }

    /// [`Self::cancel`], the callback told the get ended `end`: by a cancellation, or by the
    /// session's close.
    pub(crate) fn cancel_as(&self, end: GetOutcome) {
        self.cancel();
        self.end_as(end);
    }

    /// Whether the get was asked for `owner` ([`PortReply::owner`]): what a cancellation of
    /// that owner's gets retires.
    pub(crate) fn owned_by(&self, owner: wz_capi_port::GetsOwner) -> bool {
        self.sink.owner() == Some(owner)
    }
}

/// A get's one row as the engine keeps it once the records it keeps of a get fold into that row
/// (`wz_session_core::session_tables::GetRow`): the ABI's callback beside the token link and the
/// column hold [`GetShown`] keeps today, under the latch of its calls. What [`GetShown`] keeps
/// beside them (the timestamp's showing, the stop, the stack's arrival) and the record around it
/// are columns of the one row.
type OneGetRow<Abi> = wz_session_core::session_tables::GetRow<
    <crate::RowPolicy as wz_session_core::bounded::Storage>::Key,
    wz_session_core::row_callback::Latched<
        OneGetSink<Abi>,
        <super::CoopRows<Abi> as wz_session_core::session_tables::RowCallbacks>::Latch,
    >,
    <super::CoopRows<Abi> as wz_session_core::session_tables::RowCallbacks>::GetLegs,
>;

/// What the ABI keeps of a get in its one row: its callback, the get's link to its token, and the
/// engine's hold of the column that owns it.
#[cfg(feature = "advanced")]
type OneGetSink<Abi> = (
    <Abi as wz_session_core::callbacks::AbiCallbacks>::Reply,
    Option<TokenLink>,
    Option<wz_capi_port::column::ColumnHold>,
);
/// What the ABI keeps of a get in its one row: its callback and the get's link to its token.
#[cfg(not(feature = "advanced"))]
type OneGetSink<Abi> = (
    <Abi as wz_session_core::callbacks::AbiCallbacks>::Reply,
    Option<TokenLink>,
);

/// Whether a get's one row takes no more bytes than the get's row of the tables with the records
/// the engine keeps in it today: a get's RAM does not grow as its holders fold into one row.
const fn one_get_row_fits<Abi: EngineCallbacks>() -> bool {
    core::mem::size_of::<OneGetRow<Abi>>() <= core::mem::size_of::<super::CoopGet<Abi>>()
}

const _: () = assert!(
    one_get_row_fits::<wz_capi_port::PortCallbacks>(),
    "a get's one row takes more bytes than the records of the get it folds"
);

/// A call of a get's callback the session began under its lock and makes after it, by the one
/// hand-out (`Session::call_pinned`), riding in the walk it hands: a reply let through, a reply the
/// get held back, or its timeout. One pointer, the row's. Neither copied nor dropped unended: each
/// is ended once ([`Self::end`]), or the get's row would keep its slot for good.
#[must_use = "a call is ended, or its get's row is never let go of"]
pub(crate) struct GetCall<Abi: EngineCallbacks> {
    call: RowCall<super::GetLatched<Abi>>,
}

impl<Abi: EngineCallbacks> GetCall<Abi> {
    /// `call`, begun on a get's row.
    pub(crate) fn new(call: RowCall<super::GetLatched<Abi>>) -> Self {
        Self { call }
    }

    /// The get's record, read where its row lies.
    pub(crate) fn row(&self) -> &ReplyRow<Abi> {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a get's callback or what it is shown after it is begun but its
        // cancellation, which is atomic.
        unsafe { self.call.row() }.callback()
    }

    /// End the call: what its ender does of the get's row, the last call of a retired get letting
    /// it go (`SessionTables::release_get_over`) or waking the cancellation that waits for it.
    pub(crate) fn end(self) -> super::CallEnd {
        // SAFETY: the row lies where the call began (the tables never move a row) and keeps its
        // slot until its last call ended, which this one is not yet; a call ends with no lock held.
        unsafe { super::finish(self.call) }
    }
}

/// A get an end of gets took out of the tables (`SessionTables::take_get`), as the end's walk of
/// the one hand-out hands it once the session's lock is let go of (`Session::call_pinned`): what
/// it held, lent whole, then its timeout, through its row in hand or through the call begun on it
/// where one of it ran. Lies in the frame of the end that took it; the walk borrows it.
pub(crate) struct EndedGet<'t, Abi: EngineCallbacks> {
    /// What it held back, lent to this walk alone.
    pub(crate) held: &'t wz_session_core::reply_hold::HeldLentChain<crate::RowPolicy>,
    /// The reply its deadline owes it, after what it held.
    pub(crate) timeout: Option<&'t ReplyRef<'static>>,
    /// What it is handed through.
    pub(crate) by: EndedBy<Abi>,
}

/// What an ended get is handed through ([`EndedGet`]).
pub(crate) enum EndedBy<Abi: EngineCallbacks> {
    /// Its row, handed back by value where no call of it ran: dropped once handed, with no lock
    /// held.
    Row(ReplyRow<Abi>),
    /// The call begun on its row where one ran: ended once handed, and the call that ends last lets
    /// the row go.
    Call(GetCall<Abi>),
    /// Nothing: a call of it runs and it has nothing to hand, so the last call lets its row go.
    Nothing,
}

impl<Abi: EngineCallbacks> EndedGet<'_, Abi> {
    /// The record the get is handed through, if anything is.
    pub(crate) fn row(&self) -> Option<&ReplyRow<Abi>> {
        match &self.by {
            EndedBy::Row(row) => Some(row),
            EndedBy::Call(call) => Some(call.row()),
            EndedBy::Nothing => None,
        }
    }

    /// Hand `row`, the get's record, what the get held, then its timeout.
    pub(crate) fn hand_to(&self, row: &ReplyRow<Abi>) {
        // SAFETY: the tables stand and keep their rows apart from themselves (`ROWS_STAY_APART`),
        // and the rows of the chain are lent to this walk alone.
        unsafe { self.held.each(|reply| row.hand(&reply.record())) };
        if let Some(reply) = self.timeout {
            row.hand(reply);
        }
    }
}

#[cfg(test)]
mod tests {
    // The rows and their latch are `no_std`, so are their tests: a build without `std` runs them.
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::timeout_reply;
    use wz_session_core::row_callback::Latched;

    use super::{GetCall, GetShown, ReplyRow};
    use crate::engine::{CallEnd, GetLatched};

    /// A get's row whose callback counts what it is handed in `handed`.
    fn counting(handed: &Arc<AtomicUsize>) -> GetLatched<wz_capi_port::PortCallbacks> {
        let seen = handed.clone();
        let callback =
            ReplyCallback::shared(move |_reply: &wz_session_core::reply_sink::ReplyRef<'_>| {
                seen.fetch_add(1, Ordering::Relaxed);
            });
        Latched::new(ReplyRow::<wz_capi_port::PortCallbacks>::for_get(
            callback,
            GetShown::new(true),
        ))
    }

    /// A get ended by its answer still hands the calls the deliveries began before they retired
    /// its row, and the last of them lets the row go. Turned red by a call that reads the latch's
    /// retirement as the end of the get's delivery.
    #[test]
    fn a_get_ended_by_its_answer_hands_the_calls_begun_before_its_row_was_retired() {
        let handed = Arc::new(AtomicUsize::new(0));
        let row = counting(&handed);
        let call = GetCall::<wz_capi_port::PortCallbacks>::new(
            row.begin().expect("a standing get begins a call"),
        );
        assert!(
            !row.retire(),
            "a call runs, so the row is not let go of yet"
        );
        call.row().hand(&timeout_reply(7));
        assert_eq!(handed.load(Ordering::Relaxed), 1);
        assert!(
            matches!(call.end(), CallEnd::LetGo(_)),
            "the last call of a retired get lets its row go"
        );
        assert!(row.begin().is_none(), "a retired get begins no call");
    }

    /// A reply racing a cancellation: one call was made before the cancellation and hands its
    /// reply, one begun before it and made after it hands nothing, and no call begins after it.
    /// The callback is reached once, and never after the cancellation, while each call still ends
    /// and the last lets the row go. Turned red by `ReplyRow::hand` handing a reply without reading
    /// the cancellation, or by `ReplyRow::cancel` not marking it.
    #[test]
    fn a_reply_racing_a_cancellation_never_reaches_the_callback_after_it() {
        let handed = Arc::new(AtomicUsize::new(0));
        let row = counting(&handed);
        let before = GetCall::<wz_capi_port::PortCallbacks>::new(
            row.begin().expect("a standing get begins a call"),
        );
        let racing = GetCall::<wz_capi_port::PortCallbacks>::new(
            row.begin().expect("a standing get begins a call"),
        );
        before.row().hand(&timeout_reply(7));
        assert_eq!(handed.load(Ordering::Relaxed), 1);
        row.cancel();
        assert!(
            !row.retire(),
            "two calls run, so the row is not let go of yet"
        );
        racing.row().hand(&timeout_reply(7));
        assert_eq!(
            handed.load(Ordering::Relaxed),
            1,
            "a call made after the cancellation hands nothing"
        );
        assert!(row.begin().is_none(), "a cancelled get begins no call");
        assert!(matches!(before.end(), CallEnd::Running));
        assert!(
            matches!(racing.end(), CallEnd::LetGo(_)),
            "the last call of a cancelled get no cancellation waits for lets its row go"
        );
        assert_eq!(handed.load(Ordering::Relaxed), 1);
    }
}
