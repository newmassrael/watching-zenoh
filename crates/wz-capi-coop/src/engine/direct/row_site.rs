// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face's send place and what a take of it is made under.
//!
//! In the one-lock form (`wz_one_lock`) a face's place is a flag, which two threads must never take
//! at once and which an operation, under the session's lock, tries and passes the face over where
//! it finds it held. Both hold only while every take of the place is made under the session's
//! lock, so in that form the place ([`RowSite`]) has no door that takes it without the proof that
//! the lock is held ([`PlaceKey`]), and a hold of the place ends before the hold of the lock does.
//! In every other form the place is a lock of its own, or a flag of the program's one thread: the
//! proof says nothing, and the place's own doors ([`FaceSite`]) are reached through it as well.

#[cfg(all(
    wz_one_lock,
    any(
        wz_owes_answers,
        wz_keeps_between,
        feature = "group",
        feature = "app-transport"
    )
))]
use super::super::CoreGuard;
#[cfg(all(
    wz_send_lock,
    any(
        wz_owes_answers,
        wz_keeps_between,
        feature = "group",
        feature = "app-transport"
    )
))]
use super::super::SendHeld;
use super::*;

/// That a take of a face's send place is made in the order of the form's locks: in the one-lock
/// form, that the session's lock is held for `'h`. As it is given it tries the place alone; a take
/// that waits for the place asks for a key that says who waits ([`Self::waiting`]).
#[derive(Clone, Copy)]
pub(in crate::engine) struct PlaceKey<'h, W = Tries>(PhantomData<(&'h (), W)>);

/// Of a [`PlaceKey`] that waits for nothing.
#[derive(Clone, Copy)]
pub(in crate::engine) struct Tries;

/// Of a [`PlaceKey`] whose take waits for whatever holds the place now. Named in the forms that have a
/// door which takes such a key ([`RowSite::lend_told_under`], [`RowSite::hold_send_under`]).
#[cfg(any(
    wz_lends_actions,
    wz_owes_answers,
    feature = "group",
    all(test, wz_request_waits)
))]
#[derive(Clone, Copy)]
pub(in crate::engine) struct Waits;

/// Every wait for the send place of a face's row or a group's: who makes it, and why it may. The one list
/// of them. No group's read waits for what it owes that group where it keeps it (`wz_read_leaves`), nor
/// does the session's router for what it routes to one, which the read's thread may be routing: a send
/// holds a group's place for the whole of its message, and the socket loses what the members send
/// meanwhile.
#[derive(Clone, Copy)]
#[allow(dead_code, reason = "each form makes the waits of its own")]
pub(in crate::engine) enum Waiter {
    /// A call of the program's. One made in a callback a read runs waits as from any thread, which no
    /// type tells apart: it is the program that asks it there, and no holder of the place waits for the
    /// callback's end.
    Program,
    /// The end of a group's session, whose Close goes behind whatever holds the place: nothing is
    /// read of the group after it.
    Stop,
    /// The look that joins a group or lets go of it, made where the join changes: no socket is read
    /// meanwhile.
    Join,
    /// The step of a session its program steps, which alone writes what other threads left it: no send
    /// of that session waits with the place held.
    OwnStep,
    /// What the session writes on the link of a face, or reads of it: a send holds that place for one
    /// write, and waits for room with no place held.
    Link,
    /// The session's router, handing a group what it routes there, in a form whose groups' reads keep
    /// nothing either (`Self::ReadKeepsNone`).
    Router,
    /// A read in a form that keeps nothing of what it owes a group: its places are held by no other
    /// thread, or its sends share a lock it takes first.
    ReadKeepsNone,
    /// A group's read that answers a member's Interest in a build that keeps none (`interest-answer`
    /// off): with the answer left, the member would be told no end of what it asked.
    Answer,
}

impl<'h> PlaceKey<'h> {
    /// The key of a take that waits, made by `_who`.
    #[cfg(any(
        wz_lends_actions,
        wz_owes_answers,
        feature = "group",
        all(test, wz_request_waits)
    ))]
    #[inline(always)]
    pub(in crate::engine) fn waiting(self, _who: Waiter) -> PlaceKey<'h, Waits> {
        PlaceKey(PhantomData)
    }

    /// The session's lock is held for as long as `_core` is lent: the session's state is reached
    /// through a hold of the lock, or with the session owned whole.
    #[inline(always)]
    pub(in crate::engine) fn under<L, C, Abi>(_core: &'h EngineState<L, C, Abi>) -> Self
    where
        L: CoopLinks + 'static,
        C: ClockSource + 'static,
        Abi: EngineCallbacks,
    {
        Self(PhantomData)
    }

    /// A form whose places are taken with the session's lock held or not.
    #[cfg(all(
        not(wz_one_lock),
        any(feature = "group", wz_lends_actions, all(test, feature = "std"))
    ))]
    #[inline(always)]
    pub(in crate::engine) fn unlocked() -> Self {
        Self(PhantomData)
    }

    /// The session's lock is held for `'h`, or the session is owned whole, where neither is at
    /// hand to name.
    ///
    /// # Safety
    ///
    /// In the one-lock form the calling thread holds the session's lock for `'h`, or no other
    /// thread reaches the session.
    #[cfg(feature = "group")]
    #[inline(always)]
    pub(in crate::engine) unsafe fn held() -> Self {
        Self(PhantomData)
    }
}

/// The send place of a face's row ([`FaceSite`]), taken with a [`PlaceKey`].
pub(in crate::engine) struct RowSite<
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
>(DirectSite<L, C, Abi>);

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> RowSite<L, C, Abi> {
    /// A place that holds no parts yet. The reader it keeps once its parts go lies in the room
    /// they took, so the place grows no row (`FaceSite::KEEPS_READER_IN_PLACE`).
    pub(super) fn empty() -> Self {
        const {
            assert!(
                DirectSite::<L, C, Abi>::KEEPS_READER_IN_PLACE,
                "a face's place keeps its reader in the room of its parts"
            );
        };
        Self(FaceSite::empty())
    }

    /// The facts of the place's link that are read with no take of the place.
    #[inline(always)]
    pub(super) fn facts(&self) -> &wz_runtime_coop::faces::SiteFacts {
        self.0.facts()
    }

    /// [`FaceSite::read_wrote`], which takes no key: in this form the place is a flag no holder
    /// waits for, so the read tells the link's facts alone and never takes the place.
    #[cfg(all(wz_one_lock, wz_runtime_link_owes))]
    #[inline(always)]
    pub(super) fn read_wrote<K>(&self, mark: WriteMark, link: &K, told: &mut ReadFacts)
    where
        K: ?Sized + wz_runtime_coop::session_drive::SessionDatagramLink,
    {
        const {
            assert!(
                !wz_runtime_coop::sync::FacePlace::<DirectLock, ()>::WAITS,
                "a place the read takes with no key is one no other thread holds"
            );
        };
        self.0.read_wrote(mark, link, told);
    }

    /// [`FaceSite::empty_or_next`], by the holder of the face's read.
    #[inline(always)]
    pub(super) fn empty_under(&self, _key: PlaceKey<'_>) {
        self.0.empty_or_next();
    }

    /// [`FaceSite::empty_parts_or_next`], by a caller that may not hold the face's read.
    #[cfg(any(
        wz_joins_apart,
        all(
            test,
            feature = "std",
            feature = "queryable",
            not(all(wz_send_lock, wz_in_place))
        )
    ))]
    #[inline(always)]
    pub(super) fn empty_parts_under(&self, _key: PlaceKey<'_>) {
        self.0.empty_parts_or_next();
    }

    /// [`FaceSite::fill`].
    #[cfg(not(wz_place_waits))]
    #[inline(always)]
    pub(super) fn fill_under(
        &self,
        _key: PlaceKey<'_>,
        make: impl FnOnce() -> DirectParts<L, C, Abi>,
    ) {
        self.0.fill(make);
    }

    /// [`FaceSite::try_lend`].
    #[cfg(any(feature = "group", all(test, feature = "std")))]
    #[inline(always)]
    pub(super) fn try_lend_under<U>(
        &self,
        _key: PlaceKey<'_>,
        f: impl FnOnce(&mut DirectParts<L, C, Abi>) -> U,
    ) -> Lend<U> {
        self.0.try_lend(f)
    }

    /// [`FaceSite::lend`], what `f` left owed on the link told to the place as it lets go.
    #[cfg(wz_lends_actions)]
    #[inline(always)]
    pub(super) fn lend_told_under<U>(
        &self,
        _key: PlaceKey<'_, Waits>,
        f: impl FnOnce(&mut DirectParts<L, C, Abi>) -> U,
    ) -> Option<U> {
        let site = &self.0;
        site.lend(|parts| {
            #[cfg(wz_runtime_link_owes)]
            let mark = site.facts().write_mark();
            let lent = f(parts);
            #[cfg(wz_runtime_link_owes)]
            site.tell_written(mark, parts);
            lent
        })
    }

    /// [`FaceSite::hold_send`], the send let go of before the hold `_key` names ends.
    #[cfg(any(feature = "group", wz_owes_answers, all(test, wz_request_waits)))]
    #[inline(always)]
    pub(super) fn hold_send_under<'h>(
        &'h self,
        _key: PlaceKey<'h, Waits>,
    ) -> Option<SiteSend<'h, DirectLock, DirectParts<L, C, Abi>>> {
        self.0.hold_send()
    }

    /// [`FaceSite::try_hold_send`], the send let go of before the hold `_key` names ends.
    #[cfg(any(feature = "group", all(wz_owes_answers, wz_place_waits)))]
    #[inline(always)]
    pub(super) fn try_hold_send_under<'h>(
        &'h self,
        _key: PlaceKey<'h>,
    ) -> Lend<SiteSend<'h, DirectLock, DirectParts<L, C, Abi>>> {
        self.0.try_hold_send()
    }
}

/// The waits of a place no key is asked for, each by the [`Waiter`] that makes it: over the place's own
/// doors of the same names, which are reached through this one (`Deref`).
#[cfg(not(wz_one_lock))]
#[allow(dead_code, reason = "each form makes the waits of its own")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> RowSite<L, C, Abi> {
    /// [`FaceSite::hold_send`].
    #[inline(always)]
    pub(super) fn hold_send(
        &self,
        _who: Waiter,
    ) -> Option<SiteSend<'_, DirectLock, DirectParts<L, C, Abi>>> {
        self.0.hold_send()
    }

    /// [`FaceSite::hold_send_within`].
    #[inline(always)]
    pub(super) fn hold_send_within(
        &self,
        _who: Waiter,
        wait_ns: u64,
    ) -> Lend<SiteSend<'_, DirectLock, DirectParts<L, C, Abi>>> {
        self.0.hold_send_within(wait_ns)
    }

    /// [`FaceSite::hold_for_placing`].
    #[inline(always)]
    pub(super) fn hold_for_placing(
        &self,
        _who: Waiter,
    ) -> wz_runtime_coop::faces::SitePlacing<'_, DirectLock, DirectParts<L, C, Abi>> {
        self.0.hold_for_placing()
    }

    /// [`FaceSite::lend`].
    #[inline(always)]
    pub(super) fn lend<U>(
        &self,
        _who: Waiter,
        f: impl FnOnce(&mut DirectParts<L, C, Abi>) -> U,
    ) -> Option<U> {
        self.0.lend(f)
    }
}

/// [`wz_runtime_coop::faces::hold_written`] of `row`'s link, waited for by the `waits` named, else
/// tried.
#[cfg(any(
    wz_plans,
    wz_transmit_hold,
    wz_keeps_between,
    wz_peer_progress,
    wz_owes_answers,
    not(wz_runtime_link_owes),
    feature = "app-transport"
))]
#[inline(always)]
pub(super) fn hold_written<L, C, Abi>(
    row: &DirectFace<L, C, Abi>,
    waits: Option<Waiter>,
) -> Lend<wz_runtime_coop::faces::WrittenLink<'_, DirectLock, DirectParts<L, C, Abi>>>
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    wz_runtime_coop::faces::hold_written(row, waits.is_some())
}

/// [`wz_runtime_coop::faces::lend_written`] of `row`'s link, waited for by the `waits` named, else
/// tried.
#[cfg(any(wz_face_places, wz_send_lock))]
#[inline(always)]
pub(super) fn lend_written<L, C, Abi, U>(
    row: &DirectFace<L, C, Abi>,
    waits: Option<Waiter>,
    f: impl FnMut(&mut DirectParts<L, C, Abi>) -> U,
) -> Lend<U>
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    wz_runtime_coop::faces::lend_written(row, waits.is_some(), f)
}

/// A view of the face's link reads its place and its end off the face's row: the session's record
/// of the face, reached through the session's state, which a hold of its lock lends.
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> PeerSite
    for super::super::FaceRec<C, L, Abi>
{
    type Kind = DirectLock;
    type Parts = DirectParts<L, C, Abi>;
    type End = DirectEnd;
    const JOINS: bool = cfg!(wz_joins_apart);

    #[inline(always)]
    fn site(row: &DirectFace<L, C, Abi>) -> &DirectSite<L, C, Abi> {
        &row.site.0
    }

    #[inline(always)]
    fn end(row: &DirectFace<L, C, Abi>) -> DirectEnd {
        row.end_handle()
    }

    #[cfg(wz_joins_apart)]
    #[inline(always)]
    fn face_site(row: &DirectFace<L, C, Abi>) -> Option<&DirectSite<L, C, Abi>> {
        row.joined().then(|| &row.kernel_row().site.0)
    }

    /// The row's session is asked to end, so a look loses the link, under the place of the face it
    /// joined (`Session::lock_parting`), and closes it there.
    #[cfg(wz_joins_apart)]
    fn leave_close(row: &DirectFace<L, C, Abi>) {
        row.words.close_left.store(true, Ordering::Release);
        LinkEnd::abort(&row.end_handle());
    }
}

#[cfg(not(wz_one_lock))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> core::ops::Deref
    for RowSite<L, C, Abi>
{
    type Target = DirectSite<L, C, Abi>;

    #[inline(always)]
    fn deref(&self) -> &DirectSite<L, C, Abi> {
        &self.0
    }
}

/// What the read takes before a face's send place, in the order of the form's locks, with nothing
/// of the session held: the session's send lock where the faces share one (`wz_send_lock`), the
/// session's lock where it keeps every place (`wz_one_lock`), nothing elsewhere. Let go of after
/// the place.
#[cfg(any(
    wz_owes_answers,
    wz_keeps_between,
    feature = "group",
    feature = "app-transport",
    all(test, wz_request_waits)
))]
pub(in crate::engine) struct PlaceTurn<
    's,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    /// The session, which the holder of a group's place reaches through the turn
    /// ([`Self::split`]).
    #[cfg(feature = "group")]
    engine: &'s Session<L, C, Abi>,
    #[cfg(not(feature = "group"))]
    _of: PhantomData<&'s Session<L, C, Abi>>,
    #[cfg(wz_send_lock)]
    _send: Option<SendHeld<'s>>,
    #[cfg(all(
        wz_one_lock,
        any(wz_owes_answers, feature = "group", all(test, wz_request_waits))
    ))]
    core: CoreGuard<'s, L, C, Abi>,
    // Held alone where nothing asks the turn what the place is taken with ([`Self::key`]).
    #[cfg(all(
        wz_one_lock,
        not(any(wz_owes_answers, feature = "group", all(test, wz_request_waits)))
    ))]
    _core: CoreGuard<'s, L, C, Abi>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Take what a face's send place is taken after, to send through it ([`PlaceTurn`]).
    #[cfg(any(
        feature = "group",
        feature = "app-transport",
        wz_owes_answers,
        all(wz_keeps_between, not(wz_place_waits)),
        all(test, wz_request_waits)
    ))]
    pub(in crate::engine) fn place_turn(&self) -> PlaceTurn<'_, L, C, Abi> {
        self.turn_of(
            #[cfg(wz_send_lock)]
            Some(self.send_held()),
        )
    }

    /// [`Self::place_turn`] for the read, which waits on no send: `None` while another send holds
    /// the session's send lock, whose holder is told to wake the session's reader as it lets go
    /// (`Session::try_send_for_read`).
    #[cfg(all(any(wz_owes_answers, wz_keeps_between), wz_place_waits))]
    pub(in crate::engine) fn try_place_turn(&self) -> Option<PlaceTurn<'_, L, C, Abi>> {
        Some(self.turn_of(
            #[cfg(wz_send_lock)]
            Some(self.try_send_for_read()?),
        ))
    }

    #[cfg(any(
        wz_owes_answers,
        wz_keeps_between,
        feature = "group",
        feature = "app-transport",
        all(test, wz_request_waits)
    ))]
    fn turn_of<'s>(
        &'s self,
        #[cfg(wz_send_lock)] send: Option<SendHeld<'s>>,
    ) -> PlaceTurn<'s, L, C, Abi> {
        #[cfg(all(test, wz_one_lock))]
        self.takes.core.fetch_add(1, Ordering::Relaxed);
        PlaceTurn {
            #[cfg(feature = "group")]
            engine: self,
            #[cfg(not(feature = "group"))]
            _of: PhantomData,
            #[cfg(wz_send_lock)]
            _send: send,
            #[cfg(all(
                wz_one_lock,
                any(wz_owes_answers, feature = "group", all(test, wz_request_waits))
            ))]
            core: self.lock(),
            #[cfg(all(
                wz_one_lock,
                not(any(wz_owes_answers, feature = "group", all(test, wz_request_waits)))
            ))]
            _core: self.lock(),
        }
    }
}

#[cfg(any(wz_owes_answers, feature = "group", all(test, wz_request_waits)))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    PlaceTurn<'_, L, C, Abi>
{
    /// What the place is taken with.
    #[inline(always)]
    pub(in crate::engine) fn key(&self) -> PlaceKey<'_> {
        #[cfg(wz_one_lock)]
        {
            PlaceKey::under(&self.core.0)
        }
        #[cfg(not(wz_one_lock))]
        PlaceKey(PhantomData)
    }

    /// What the place is taken with, and the session as a holder of the place reaches it.
    #[cfg(feature = "group")]
    pub(in crate::engine) fn split(&mut self) -> (PlaceKey<'_>, PlaceSession<'_, L, C, Abi>) {
        (
            PlaceKey(PhantomData),
            PlaceSession {
                engine: self.engine,
                #[cfg(wz_one_lock)]
                core: &mut self.core,
            },
        )
    }
}

/// The session as a holder of a face's send place reaches it ([`PlaceTurn::split`]): through a
/// take of its lock, or, in the one-lock form, through the hold the turn took before the place.
#[cfg(feature = "group")]
pub(in crate::engine) struct PlaceSession<
    't,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    engine: &'t Session<L, C, Abi>,
    #[cfg(wz_one_lock)]
    core: &'t mut Confined<EngineState<L, C, Abi>>,
}

#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    PlaceSession<'_, L, C, Abi>
{
    /// The session's state, as [`Session::live`] lends it.
    pub(in crate::engine) fn live(
        &mut self,
    ) -> Option<impl DerefMut<Target = Confined<EngineState<L, C, Abi>>> + '_> {
        #[cfg(wz_one_lock)]
        {
            (self.engine.shut().is_none()).then_some(&mut *self.core)
        }
        #[cfg(not(wz_one_lock))]
        self.engine.live()
    }
}
