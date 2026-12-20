// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The requesting end of a query on the cooperative engine: a get is one row of the session's
//! tables (`GetRow`: its request id, gate, consolidation, legs, deadline, how it stands, whether
//! its replies show their timestamps), and its callback that row's column ([`GetSink`]), whose
//! life is the row's latch (P11), as a subscriber's is. A reply let through to the get is handed to
//! the callback by a call begun on the row under the session's lock and made after it
//! ([`GetCall`]); the call that ends last of a get retired while it ran lets its row go where it
//! lies (`SessionTables::release_get_over`).
//!
//! A get ends in one of two ways, and its calls tell them apart by the row's fate. Ended by its
//! answer or its deadline, it still hands what it held back and its timeout, by the hand-out that
//! took its row out of the tables. Stopped by its asker, by the error its call answers, or by the
//! session's close, it hands nothing more: a call begun before the stop and made after it hands
//! nothing, and the cancellation returns only once no call of it runs, as zenoh and zenoh-pico end
//! a get's delivery when its asker undeclares it.

use wz_capi_port::cancellation::TokenLink;
use wz_capi_port::{EngineCallbacks, GetOutcome, PortReply};
use wz_session_core::bounded::Storage;
use wz_session_core::callbacks::GetCallback;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::row_callback::{RowCall, RowCallback};
use wz_session_core::session_tables::RowCallbacks;

use super::CoopGet;

/// What the ABI keeps of a get in its one row, as that row's callback: the program's callback, the
/// get's registration on the token its caller asked it under (`wz_capi_port::SessionApi::issue_get`),
/// registered once the row lies where it stays, before the get's first leg is asked, and the
/// engine's hold of the place of the column that owns the get ([`PortReply::owned_context`]). The
/// link and the hold are let go of after the callback, whose drop is the get's end, so a cancel
/// waiting on the link returns after it.
pub(crate) struct GetSink<R> {
    reply: R,
    link: Option<TokenLink>,
    #[cfg(feature = "advanced")]
    _hold: Option<wz_capi_port::column::ColumnHold>,
}

/// A get's callback of an engine's ABI, as its row keeps it.
pub(crate) type ReplySink<Abi> = GetSink<<Abi as wz_session_core::callbacks::AbiCallbacks>::Reply>;

impl<R: PortReply> GetSink<R> {
    /// A get handing its replies to `reply`, with a link for its token when `cancellable`, which
    /// the get's issue registers once the row lies where it stays (`Session::ask_legs`), holding
    /// the place of the column that owns it while its row stands (`hold`).
    pub(crate) fn new(
        reply: R,
        cancellable: bool,
        #[cfg(feature = "advanced")] hold: Option<wz_capi_port::column::ColumnHold>,
    ) -> Self {
        Self {
            reply,
            link: cancellable.then(TokenLink::new),
            #[cfg(feature = "advanced")]
            _hold: hold,
        }
    }

    /// The program's callback.
    pub(crate) fn reply(&self) -> &R {
        &self.reply
    }

    /// The get's link, where its row lies.
    pub(crate) fn link(&self) -> Option<&TokenLink> {
        self.link.as_ref()
    }

    /// Tell the get's callback how the get ended, with the session held, as its row is retired.
    pub(crate) fn end_as(&self, end: GetOutcome) {
        self.reply.note_end(end);
    }
}

// A get's callback is called where its row lies; its link leaves its token's list as the row is
// retired, where it lies: the tables move the retired row out of its slot to let it go, and a
// token reaches a listed link where it lies. The token still counts the link until the row is let
// go of, after its callback.
impl<R> RowCallback for GetSink<R> {
    const CALLED: bool = true;

    #[inline]
    fn retiring(&self) {
        if let Some(link) = &self.link {
            link.leave_token();
        }
    }
}

/// Hand `reply` to the callback of the get whose row is `row`, told to leave its timestamp out
/// unless the get shows it, unless the get was stopped since: the one hand of a reply to a get, a
/// call begun on its row or the hand-out of its end. A call begun before an end by answer or by
/// deadline still hands it, and the callback is dropped only once the last call ended.
fn hand<Abi: EngineCallbacks>(row: &CoopGet<Abi>, reply: &ReplyRef<'_>) {
    hand_by::<Abi>(row.callback(), row.fate(), row.exposes(), reply);
}

/// Hand `reply` to `callback`, a get's, as its fate `fate` lets it, with its timestamp where the
/// get shows it (`expose`): the one hand of a reply, whether its row lies where it is or was let
/// go of as its end took it.
fn hand_by<Abi: EngineCallbacks>(
    callback: &super::GetLatched<Abi>,
    fate: wz_session_core::session_tables::GetFate,
    expose: bool,
    reply: &ReplyRef<'_>,
) {
    if fate.hands() {
        callback.reply.hand(reply, expose);
    }
}

/// Refuse the get whose row is `row`, with the session held, in the hold that decides the call
/// answers an error: no call of its callback hands anything from here, and its callback is told it
/// was refused whatever end its retirement notes after (`PortReply::refuse`).
pub(crate) fn refuse<Abi: EngineCallbacks>(row: &CoopGet<Abi>) {
    row.give_fate(wz_session_core::session_tables::GetFate::Refused);
    row.callback().reply.refuse();
}

/// A call of a get's callback the session began under its lock and makes after it, by the one
/// hand-out (`Session::call_pinned`), riding in the walk it hands: a reply let through, a reply the
/// get held back, or its timeout. One pointer, the row's. Neither copied nor dropped unended: each
/// is ended once ([`Self::end`]), or the get's row would keep its slot for good.
#[must_use = "a call is ended, or its get's row is never let go of"]
pub(crate) struct GetCall<Abi: EngineCallbacks> {
    call: RowCall<CoopGet<Abi>>,
}

impl<Abi: EngineCallbacks> GetCall<Abi> {
    /// `call`, begun on a get's row.
    pub(crate) fn new(call: RowCall<CoopGet<Abi>>) -> Self {
        Self { call }
    }

    /// The get's row, read where it lies.
    fn row(&self) -> &CoopGet<Abi> {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a get's row after it is begun but its fate, which is atomic.
        unsafe { self.call.row() }
    }

    /// Hand `reply` to the get's callback, unless the get was stopped since ([`hand`]).
    pub(crate) fn hand(&self, reply: &ReplyRef<'_>) {
        hand::<Abi>(self.row(), reply);
    }

    /// End the call: what its ender does of the get's row, the last call of a retired get letting
    /// it go (`SessionTables::release_get_over`) or waking the cancellation that waits for it.
    pub(crate) fn end(self) -> super::CallEnd {
        // SAFETY: the row lies where the call began (the tables never move a row) and keeps its
        // slot until its last call ended, which this one is not yet; a call ends with no lock held.
        unsafe { super::finish(self.call) }
    }
}

/// A get an end of gets took out of the tables, as the end's walk of the one hand-out hands it once
/// the session's lock is let go of (`Session::call_pinned`): what it held, lent whole, then its
/// timeout, through its row in hand or through the call begun on its row where one of it ran.
pub(crate) type TakenGet<Abi> =
    wz_session_core::session_tables::TakenGet<super::CoopRows<Abi>, crate::RowPolicy>;

/// Whether an ended get is handed through anything ([`hand_ended`]): the callback its row left
/// where no call of it ran, or the call begun as it was taken; neither where the last call of it
/// lets the row go.
pub(crate) fn hands_ended<Abi: EngineCallbacks>(taken: &TakenGet<Abi>) -> bool {
    taken.callback.is_some() || taken.call.is_some()
}

/// Hand `reply` to an ended get, through the callback its row left, as the fate it was taken with
/// lets it, which no one writes after, or else through its row where a call begun as it was taken
/// keeps it ([`hand`]).
fn hand_taken<Abi: EngineCallbacks>(taken: &TakenGet<Abi>, reply: &ReplyRef<'_>) {
    match (&taken.callback, &taken.call) {
        (Some(callback), _) => hand_by::<Abi>(callback, taken.end, taken.expose, reply),
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a get's row after it is begun but its fate, which is atomic.
        (None, Some(call)) => hand::<Abi>(unsafe { call.row() }, reply),
        (None, None) => {}
    }
}

/// Hand an ended get what it held, then its timeout ([`hand_taken`]): nothing for a get its end
/// stopped.
pub(crate) fn hand_ended<Abi: EngineCallbacks>(taken: &TakenGet<Abi>) {
    if !hands_ended(taken) {
        return;
    }
    let rid = wz_session_core::session_tables::request_of(taken.handle);
    // SAFETY: the tables stand and keep their rows apart from themselves (`ROWS_STAY_APART`),
    // and the rows of the chain are lent to this walk alone.
    unsafe {
        taken
            .held
            .each(|reply| hand_taken::<Abi>(taken, &reply.record(rid)))
    };
    if let Some(reply) = &taken.timeout {
        hand_taken::<Abi>(taken, reply);
    }
}

/// A reading of a get's row taken before its holders folded into it, in one form of the build: the
/// pointer's bits, the row's feature columns ([`row_form`]) and the row's bytes less its legs and
/// its key, whose widths the build's configuration sets.
pub type GetRowReading = (u32, u8, usize);

/// The feature columns of a get's row in this build: the session's tables' own, the column hold
/// `advanced` adds to the callback's, and whether the ABI's callback holds the program's function
/// told the get's end beside its closure (`tells_end`), which its ABI's own feature builds.
const fn row_form(tells_end: bool) -> u8 {
    wz_session_core::session_tables::GET_ROW_FEATURES
        | (cfg!(feature = "advanced") as u8) << 4
        | (tells_end as u8) << 5
}

/// Whether a get's row for `Abi` takes no more bytes than `before` read of it in this build's form,
/// so a get's RAM does not grow as its holders fold into one row. A form `before` holds no reading
/// of is not judged. `tells_end` says whether the ABI's callback holds a function told the get's
/// end, a column of the form only the ABI knows.
///
/// The row is judged whole, against the reading with this build's legs and key put back, in whole
/// units of the row's alignment: a column narrower than the reading's (the count of Finals a build
/// without `get-legs-by-face` keeps, four bytes where the reading's legs took eight) leaves the
/// padding beside it in the row, which is the row's bytes in either form and no growth of it.
pub const fn get_row_fits<Abi: EngineCallbacks>(tells_end: bool, before: &[GetRowReading]) -> bool {
    let row = size_of::<CoopGet<Abi>>();
    let configured = size_of::<<super::CoopRows<Abi> as RowCallbacks>::GetLegs>()
        .saturating_add(size_of::<Option<<crate::RowPolicy as Storage>::Key>>());
    let mut rest = before;
    while let [(bits, form, was), after @ ..] = rest {
        let bound = match was
            .saturating_add(configured)
            .checked_next_multiple_of(align_of::<CoopGet<Abi>>())
        {
            Some(bound) => bound,
            None => usize::MAX,
        };
        if *bits == usize::BITS && *form == row_form(tells_end) && row > bound {
            return false;
        }
        rest = after;
    }
    true
}

/// The row of a get before the fold, read at 2075c50226 (its base on main) by
/// `bx -- cargo check -p wz-capi-coop --features query` on x86_64 and with
/// `--no-default-features --features query --target thumbv7em-none-eabihf`: 200 and 144 bytes, its
/// legs 8 and 4, its key 16 and 12, with the column `storage-profile` adds: 176 and 128 bytes else.
const BEFORE_FOLD: [GetRowReading; 2] = [(64, 0b10, 176), (32, 0b10, 128)];

const _: () = assert!(
    get_row_fits::<wz_capi_port::PortCallbacks>(false, &BEFORE_FOLD),
    "a get's one row takes more bytes than the records of the get it folds"
);

/// A reading of a write filter's row in one form of the build: the pointer's bits, the row's
/// feature columns ([`filter_row_form`]) and the row's bytes.
pub type FilterRowReading = (u32, u16, usize);

/// The feature columns of a write filter's row in this build: the session's tables' own, and
/// whether the tables take their memory on use, which sizes the row's key.
const fn filter_row_form() -> u16 {
    wz_session_core::session_tables::WRITE_FILTER_ROW_FEATURES << 1 | cfg!(wz_on_use) as u16
}

/// Whether a write filter's row takes no more bytes than `before` read of it in this build's
/// form, so a querier's facts folded into the row grow no RAM. A form `before` holds no reading
/// of is not judged.
pub const fn filter_row_fits(before: &[FilterRowReading]) -> bool {
    let bytes = size_of::<
        wz_session_core::session_tables::WriteFilterRow<<crate::RowPolicy as Storage>::Key>,
    >();
    let mut rest = before;
    while let [(bits, form, was), after @ ..] = rest {
        if *bits == usize::BITS && *form == filter_row_form() && bytes > *was {
            return false;
        }
        rest = after;
    }
    true
}

/// The row of a write filter as the merge-base d06ef06537 held it, read by `bx -- cargo check` of
/// `-p wz-capi-coop --features query` on x86_64, of `--no-default-features --features query
/// --target thumbv7em-none-eabihf`, and of `-p wz-capi-pico`: 152, 104 and 144 bytes, which the
/// finished fold holds with the querier's timeout in the row.
const FILTER_ROW_HELD: [FilterRowReading; 3] = [(64, 1248, 152), (32, 1056, 104), (64, 1121, 144)];

const _: () = assert!(
    filter_row_fits(&FILTER_ROW_HELD),
    "a write filter's row takes more bytes than the fold's steps hold it to"
);

#[cfg(test)]
mod tests {
    // The rows and their latch are `no_std`, so are their tests: a build without `std` runs them.
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use wz_capi_port::ReplyCallback;
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::reply_sink::{timeout_reply, DeadlineTold, ReplyRef};
    use wz_session_core::row_callback::Latched;
    use wz_session_core::session_tables::{GetFate, GetRow};

    use super::{hand_ended, hands_ended, refuse, GetCall, GetSink, TakenGet};
    use crate::engine::{CallEnd, CoopGet};

    type Port = wz_capi_port::PortCallbacks;

    /// A standing get's row, its replies shown their timestamps, whose callback counts what it is
    /// handed in `handed`.
    fn counting(handed: &Arc<AtomicUsize>) -> CoopGet<Port> {
        let seen = handed.clone();
        let callback = ReplyCallback::shared(move |_reply: &ReplyRef<'_>| {
            seen.fetch_add(1, Ordering::Relaxed);
        });
        GetRow::new(
            None,
            ConsolidationMode::None,
            Default::default(),
            u64::MAX,
            DeadlineTold::Silent,
            true,
            Latched::new(GetSink::new(
                callback,
                false,
                #[cfg(feature = "advanced")]
                None,
            )),
        )
    }

    /// A get ended by its answer still hands the calls the deliveries began before they retired
    /// its row, and the last of them lets the row go. Turned red by a call that reads the latch's
    /// retirement, or the answer written to the row's fate, as the end of the get's delivery.
    #[test]
    fn a_get_ended_by_its_answer_hands_the_calls_begun_before_its_row_was_retired() {
        let handed = Arc::new(AtomicUsize::new(0));
        let row = counting(&handed);
        let call = GetCall::<Port>::new(row.begin().expect("a standing get begins a call"));
        assert!(row.give_fate(GetFate::Answered));
        assert!(
            !row.callback().retire(),
            "a call runs, so the row is not let go of yet"
        );
        call.hand(&timeout_reply(7));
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
    /// and the last lets the row go. Turned red by `hand` handing a reply without reading the
    /// row's fate, or by a cancellation the fate does not take.
    #[test]
    fn a_reply_racing_a_cancellation_never_reaches_the_callback_after_it() {
        let handed = Arc::new(AtomicUsize::new(0));
        let row = counting(&handed);
        let before = GetCall::<Port>::new(row.begin().expect("a standing get begins a call"));
        let racing = GetCall::<Port>::new(row.begin().expect("a standing get begins a call"));
        before.hand(&timeout_reply(7));
        assert_eq!(handed.load(Ordering::Relaxed), 1);
        assert!(row.give_fate(GetFate::Cancelled));
        assert!(
            !row.callback().retire(),
            "two calls run, so the row is not let go of yet"
        );
        racing.hand(&timeout_reply(7));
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

    /// A refused get hands nothing from the refusal on, even one its answer ended first, and a
    /// later end does not make it hand again. The CONTROL is the call made before the refusal.
    /// Turned red by `refuse` leaving the row's fate as it stood.
    #[test]
    fn a_refused_get_hands_nothing_whatever_end_comes_after() {
        let handed = Arc::new(AtomicUsize::new(0));
        let row = counting(&handed);
        let call = GetCall::<Port>::new(row.begin().expect("a standing get begins a call"));
        call.hand(&timeout_reply(7));
        assert_eq!(handed.load(Ordering::Relaxed), 1, "CONTROL: handed before");
        assert!(row.give_fate(GetFate::Answered));
        refuse::<Port>(&row);
        assert_eq!(row.fate(), GetFate::Refused);
        assert!(
            !row.give_fate(GetFate::Cancelled),
            "no later stop replaces it"
        );
        call.hand(&timeout_reply(7));
        assert_eq!(
            handed.load(Ordering::Relaxed),
            1,
            "nothing after the refusal"
        );
        assert!(!row.callback().retire(), "a call runs");
        assert!(matches!(call.end(), CallEnd::LetGo(_)));
    }

    /// An ended get, taken with nothing left of it in the tables but its callback, as the end's
    /// walk reads it.
    fn taken(row: CoopGet<Port>) -> TakenGet<Port> {
        TakenGet::<Port> {
            handle: wz_session_core::session_tables::PendingGetHandle::from_bits(
                core::num::NonZeroU32::MIN,
            )
            .expect("an index half that is not zero"),
            end: row.fate(),
            told: DeadlineTold::Reply,
            expose: row.exposes(),
            callback: Some(row.into_callback()),
            timeout: Some(timeout_reply(7)),
            held: wz_session_core::reply_hold::HeldLentChain::none(),
            call: None,
            more: false,
        }
    }

    /// An ended get whose row the tables let go of is handed its timeout through the callback the
    /// row left where its end hands, and nothing where its end stopped it; one taken with no
    /// callback in hand and no call of it hands through nothing. Turned red by `hand_by` handing
    /// without reading the fate it was taken with, or by `hands_ended` answering true for neither.
    #[test]
    fn an_ended_get_in_hand_hands_as_its_fate_says() {
        let handed = Arc::new(AtomicUsize::new(0));
        let answered = counting(&handed);
        assert!(answered.give_fate(GetFate::Answered));
        let answered = taken(answered);
        assert!(hands_ended(&answered));
        hand_ended(&answered);
        assert_eq!(handed.load(Ordering::Relaxed), 1, "CONTROL: its timeout");
        let refused = counting(&handed);
        refuse::<Port>(&refused);
        let refused = taken(refused);
        hand_ended(&refused);
        assert_eq!(
            handed.load(Ordering::Relaxed),
            1,
            "a refused get hands nothing"
        );
        let mut gone = taken(counting(&handed));
        drop(gone.callback.take());
        assert!(!hands_ended(&gone), "no callback in hand and no call");
    }

    /// A row is judged whole against a reading with this build's legs and key put back, rounded up
    /// to the row's alignment: a reading a byte short of the row's own columns still fits, as the
    /// padding beside a narrower column is the row's, and a reading a whole unit short does not. A
    /// reading of another form judges nothing. Turned red by a judge that takes the columns' widths
    /// off the row instead, which refuses the reading a byte short.
    #[test]
    fn a_row_is_judged_whole_with_the_padding_its_columns_leave() {
        use super::{get_row_fits, row_form, GetRowReading};
        use wz_session_core::bounded::Storage;
        use wz_session_core::session_tables::RowCallbacks;

        let row = size_of::<CoopGet<Port>>();
        let align = align_of::<CoopGet<Port>>();
        assert!(align > 1, "a row of words leaves padding to judge");
        let configured = size_of::<<crate::engine::CoopRows<Port> as RowCallbacks>::GetLegs>()
            + size_of::<Option<<crate::RowPolicy as Storage>::Key>>();
        let was = row - configured;
        let reading = |was: usize| -> [GetRowReading; 1] { [(usize::BITS, row_form(false), was)] };
        assert!(get_row_fits::<Port>(false, &reading(was)));
        assert!(get_row_fits::<Port>(false, &reading(was - 1)));
        assert!(!get_row_fits::<Port>(false, &reading(was - align)));
        assert!(get_row_fits::<Port>(
            false,
            &[(usize::BITS, row_form(false) ^ 1, 0)]
        ));
        // A row whose callback is told its get's end is held to a reading of that form alone.
        assert!(get_row_fits::<Port>(true, &reading(0)));
        assert!(!get_row_fits::<Port>(
            true,
            &[(usize::BITS, row_form(true), 0)]
        ));
    }
}
