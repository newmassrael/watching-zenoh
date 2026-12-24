// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the holders of a face outside the router's tables read and write of it.
//!
//! A chain of fragments sent off the router's threads, the waker a link was handed and an engine
//! that waits at a face's gate each outlive the guard of the tables they were made under, and
//! may outlive the face. None of them needs the face itself: [`HolderMarks`] is all they reach, so
//! one block holds it for the three, and the session behind the face is kept by none of them.

use core::sync::atomic::{AtomicBool, Ordering};

/// How many lanes a destination sends in, each with a chain of its own.
pub(super) const LANES: usize = 2;

/// The marks of one face, for the engine's wake `W`.
pub(super) struct HolderMarks<W> {
    /// What the face, as a SOURCE, waits on while it is gated
    /// ([`RouterInbound::read_gate`](crate::router_inbound::RouterInbound::read_gate)): the pass
    /// that takes its last gate away wakes it, once, with a stored permit, and no other face's
    /// release or link's room does.
    gate: W,
    /// Whether a chain of fragments is being sent to the face, as a DESTINATION, off the router's
    /// threads, in each lane: while it is, what is routed to the face in that lane is held behind
    /// it, so that it keeps its place in the order.
    chains: [AtomicBool; LANES],
    /// Raised by the face's link, as a DESTINATION's, when it has room again, from the hold that
    /// began what the face holds; taken by the next message routed to it.
    room: AtomicBool,
}

impl<W> HolderMarks<W> {
    /// The marks of a face that has just registered, whose gate wakes `gate`: no chain being
    /// sent, no room told.
    pub(super) fn new(gate: W) -> Self {
        Self {
            gate,
            chains: [AtomicBool::new(false), AtomicBool::new(false)],
            room: AtomicBool::new(false),
        }
    }

    /// What a gated face waits on.
    pub(super) fn gate(&self) -> &W {
        &self.gate
    }

    /// Whether a chain is being sent to the face in `lane`.
    pub(super) fn chain_goes(&self, lane: usize) -> bool {
        self.chains[lane].load(Ordering::SeqCst)
    }

    /// Mark that a chain is being sent to the face in `lane`, or that it has gone.
    pub(super) fn set_chain(&self, lane: usize, goes: bool) {
        self.chains[lane].store(goes, Ordering::SeqCst);
    }

    /// The link told of room.
    pub(super) fn tell_room(&self) {
        self.room.store(true, Ordering::SeqCst);
    }

    /// Whether the link told of room since this was last asked.
    pub(super) fn take_room(&self) -> bool {
        self.room.swap(false, Ordering::SeqCst)
    }
}

impl<W> AsRef<W> for HolderMarks<W> {
    fn as_ref(&self) -> &W {
        &self.gate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain marked in one lane is no chain of the other, and its end takes its own mark away.
    /// Turned red by `set_chain` or `chain_goes` reading another lane's place.
    #[test]
    fn a_chain_is_marked_in_its_own_lane() {
        let marks = HolderMarks::new(());
        for lane in 0..LANES {
            marks.set_chain(lane, true);
            assert!(marks.chain_goes(lane), "lane {lane}");
            assert!(!marks.chain_goes(1 - lane), "the lane beside {lane}");
            marks.set_chain(lane, false);
            assert!(!marks.chain_goes(lane), "lane {lane} once it has gone");
        }
    }

    /// Room told is taken once. Turned red by `take_room` leaving the mark raised.
    #[test]
    fn room_told_is_taken_once() {
        let marks = HolderMarks::new(());
        assert!(!marks.take_room(), "none was told");
        marks.tell_room();
        assert!(marks.take_room());
        assert!(!marks.take_room());
    }
}
