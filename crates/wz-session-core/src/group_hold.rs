// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What proves that the walk of a group's datagram holds the lock the group's member table is read
//! and changed under, where the table lies.
//!
//! The walk's host lets that lock go while it hands a record out, and takes it again when the walk
//! asks it to (`EventSink::hold`), not after each record: a run of datagrams of one record each
//! takes the lock once a datagram. So the table is reached only with a [`Hold`]
//! ([`TableRef::get`](crate::multicast_dispatch::TableRef::get),
//! [`TableRef::exclusive`](crate::multicast_dispatch::TableRef::exclusive)), which a walk has from
//! its `Held`, the sink it holds the lock of; and to hand records out it gives the `Held` away
//! (`Held::lend`), so a reach of the table after them needs a `Held` made anew.

use core::marker::PhantomData;

#[cfg(feature = "storage-profile")]
use crate::driver_loop::{EventSink, IterationEvent};

/// That the lock a group's member table is read and changed under is held for `'h`, and nothing is
/// handed out meanwhile.
#[derive(Debug, Clone, Copy)]
pub struct Hold<'h>(PhantomData<&'h ()>);

impl Hold<'_> {
    /// The hold of a caller with no sink to have it from: one that opens the group's session or
    /// begins its step, before anything is handed out, or reads a table nothing else reaches.
    ///
    /// # Safety
    ///
    /// While the answer, or a reference to a table had with it, is used, the table's lock is held
    /// or nothing else reaches the table, and nothing is handed out.
    pub unsafe fn assume() -> Self {
        Self(PhantomData)
    }
}

/// The sink of a group's walk, with the lock the group's member table is read under held: what
/// a [`Hold`] is had from. An event leaves the lock held; records are handed through the sink given
/// away ([`Self::lend`]), which may let the lock go.
#[cfg(feature = "storage-profile")]
pub struct Held<'s, F: EventSink + ?Sized> {
    sink: &'s mut F,
}

#[cfg(feature = "storage-profile")]
impl<'s, F: EventSink + ?Sized> Held<'s, F> {
    /// `sink` with its lock held, taken where an earlier record let it go ([`EventSink::hold`]).
    #[inline(always)]
    pub fn of(sink: &'s mut F) -> Self {
        sink.hold();
        Self { sink }
    }

    /// That the lock is held, for as long as nothing is handed out.
    #[inline(always)]
    pub fn hold(&self) -> Hold<'_> {
        Hold(PhantomData)
    }

    /// Tell the sink `event`, after which its lock is held again.
    #[inline(always)]
    pub fn event(&mut self, event: IterationEvent<'_, '_>) {
        self.sink.event(event);
    }

    /// Tell the sink that messages of `member` were lost, an answer among them it may be
    /// ([`IterationEvent::AnswersMissed`]), whose records are handed under the tag `sender`, the member
    /// named ahead of it.
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-join",
        feature = "codec-frame",
        feature = "codec-close"
    ))]
    #[cold]
    #[inline(never)]
    pub(crate) fn miss_answers(
        &mut self,
        member: Option<crate::session_zid::SessionZid>,
        sender: u64,
    ) {
        if let Some(member) = member {
            self.event(IterationEvent::MulticastSource(member));
        }
        self.event(IterationEvent::AnswersMissed(sender));
    }

    /// Tell the sink that `missing` numbers of a member's channel were jumped over
    /// ([`IterationEvent::FramesMissed`]).
    #[cfg(wz_group_counts_loss)]
    #[cold]
    #[inline(never)]
    pub(crate) fn miss_frames(&mut self, missing: u32) {
        self.event(IterationEvent::FramesMissed(missing));
    }

    /// Whether the host has room for what it keeps beside a member's row grown past the most the
    /// table grew to ([`EventSink::room_for_member`]), asked with the lock held.
    #[inline(always)]
    pub fn room_for_member(&self) -> bool {
        self.sink.room_for_member()
    }

    /// The last entity id the host's session has handed out ([`EventSink::given`]).
    #[cfg(wz_keeps_unmet)]
    pub(crate) fn given(&self) -> crate::wire_id::EntityId {
        self.sink.given()
    }

    /// Tell the sink when what is handed from here on came ([`EventSink::came_after`]).
    #[cfg(wz_keeps_unmet)]
    pub(crate) fn came_after(&mut self, given: crate::wire_id::EntityId) {
        self.sink.came_after(given);
    }

    /// Walk `walk`, one that hands the sink no record (`LentWalk::shown_to`): the lock stays held.
    #[cfg(any(wz_keeps_unmet, wz_hears_lists))]
    pub(crate) fn show(
        &mut self,
        walk: &mut crate::driver_loop::LentWalk<'_>,
    ) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
        debug_assert!(!walk.lends, "a walk that hands records out");
        self.sink.walk_lent(walk)
    }

    /// The sink, to hand records to.
    #[inline(always)]
    pub fn lend(self) -> &'s mut F {
        self.sink
    }
}

/// A sink that keeps whether its lock is held, and lets it go for each record as a host that
/// shares what the walk reads with other threads does.
#[cfg(all(test, feature = "storage-profile"))]
#[derive(Default)]
pub(crate) struct Locked {
    /// Whether the lock is held.
    pub(crate) held: bool,
    /// How often the lock was taken.
    pub(crate) takes: usize,
    /// Of each record handed, whether the lock was held as it was.
    pub(crate) handed: alloc::vec::Vec<bool>,
}

#[cfg(all(test, feature = "storage-profile"))]
impl EventSink for Locked {
    fn event(&mut self, _event: IterationEvent<'_, '_>) {
        self.hold();
    }

    fn hold(&mut self) {
        self.takes += usize::from(!self.held);
        self.held = true;
    }

    fn record(&mut self, _record: crate::driver_loop::InPlaceRecord<'_, '_>) {
        self.handed.push(self.held);
        self.held = false;
    }

    fn takes_units(&mut self, _begun: bool) {}
}

#[cfg(all(test, feature = "storage-profile"))]
mod tests {
    use super::{Held, Locked};

    /// The proof is had of a sink that holds its lock: the first takes it, the next finds it held,
    /// and one made after a record takes it again. Turned red by a `Held` made without asking
    /// (`Held::of`).
    #[test]
    fn a_hold_is_taken_of_the_sink_where_a_record_let_it_go() {
        let mut sink = Locked::default();
        let _ = Held::of(&mut sink).hold();
        assert_eq!((sink.held, sink.takes), (true, 1));
        let _ = Held::of(&mut sink).hold();
        assert_eq!((sink.held, sink.takes), (true, 1), "held already");
        sink.held = false;
        let _ = Held::of(&mut sink).hold();
        assert_eq!((sink.held, sink.takes), (true, 2), "let go of since");
        assert!(sink.handed.is_empty());
    }
}
