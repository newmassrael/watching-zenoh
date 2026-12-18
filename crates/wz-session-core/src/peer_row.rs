// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One peer's row: everything a session keeps of one face and its link, in one value of the
//! session's table of faces, as zenoh-pico keeps a peer in one record
//! (`include/zenoh-pico/transport/transport.h` @ `typedef struct _z_transport_peer_unicast_t`):
//! the face's number and the life of its link, what its peer wrote, what its watchers are still to
//! be told, what its life left of the link, the dial under way, the link's body and session where
//! they lie, the read and send halves, and the face's marks in one word.
//!
//! The parts whose types are an engine's (the link's body and session, the read slot, the send
//! place, the dial) are named by the engine ([`PeerParts`]); the row lays them out in one place
//! and is the one owner of each. The body and the session are written where they lie and never
//! moved ([`PeerRoom`]); which of them holds a value is the row's link stage
//! ([`LinkStage`]).
//!
//! The marks a face's holders write without the session's lock share one word ([`PeerWord`]):
//! the gate on the link's sends in its two low bits, the face's marks above them, and the gate's
//! generation in the bits left, so a generation that wraps carries into no mark.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::bounded::Storage;
use crate::dropped::DroppedLog;
use crate::face_table::FaceUp;
use crate::link_life::FaceLife;
use crate::peer_tables::PeerTables;
use crate::runtime_cell::WordCell;

/// The types an engine lays one peer's row out of ([`PeerRow`]).
pub trait PeerParts {
    /// The storage policy of the peer's tables.
    type Storage: Storage;
    /// How the face reads its peer's Responses (`()` in a session that asks no get).
    type Replies;
    /// What the face's watchers are still to be told of it.
    type Told;
    /// What the engine keeps of the face beside its link's life: the telling of the session's
    /// declarations to the peer and what the link said of its peer.
    type Up;
    /// What the row keeps of the endpoint of a link made for the face and not placed yet.
    type Made;
    /// A dial under way of the face's link.
    type Dial;
    /// The link's body: its socket and its stream's state and buffers.
    type Body;
    /// The link's session: its sequence numbers, lease, and transmit state.
    type Session;
    /// The face's read slot: the column the read walks and what it holds of the link.
    type Rx;
    /// The face's send place.
    type Tx;
    /// The face's read half: the dues the read keeps of the face.
    type Read;
    /// The word the face's marks lie in ([`PeerWord`]).
    type Word: WordCell;
    /// What else a form of the engine keeps of the face: counts, times and handles of its own.
    type Extra;
}

/// Where a face's link stands as the row holds it: the life of the link is the row's `life`;
/// this is which of the row's rooms hold a value.
pub enum LinkStage<M> {
    /// No link: the body and the session rooms hold nothing.
    Idle,
    /// A dial under way, in the row's `dial`.
    Dialing,
    /// A link made for the face whose handshake is not begun: its body lies in the row's body
    /// room, `M` what the row keeps of its endpoint.
    Made(M),
    /// A link in its handshake or established: its body and its session lie in the rooms.
    Placed,
}

impl<M> LinkStage<M> {
    /// Whether the body room holds a link.
    pub fn holds_body(&self) -> bool {
        matches!(self, LinkStage::Made(_) | LinkStage::Placed)
    }

    /// Whether the session room holds the link's session.
    pub fn holds_session(&self) -> bool {
        matches!(self, LinkStage::Placed)
    }
}

/// A room of the row a value is written in where it lies and never moved; whether it holds one
/// is the row's to say ([`LinkStage`]).
pub struct PeerRoom<V>(UnsafeCell<MaybeUninit<V>>);

impl<V> PeerRoom<V> {
    /// A room that holds nothing.
    pub const fn empty() -> Self {
        Self(UnsafeCell::new(MaybeUninit::uninit()))
    }

    /// Where a value of the room lies, to write it or reach it.
    pub fn room(&self) -> NonNull<MaybeUninit<V>> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { NonNull::new_unchecked(self.0.get()) }
    }
}

impl<V> Default for PeerRoom<V> {
    fn default() -> Self {
        Self::empty()
    }
}

/// What a face's life left of its link and what the engine keeps beside it, together: what the
/// look at the life writes (`link`) and the engine's own (`engine`).
pub struct PeerUp<E> {
    /// What the face's life left of its link.
    pub link: FaceUp,
    /// What the engine keeps of the face beside its link.
    pub engine: E,
}

/// Where each mark of a face lies in its word ([`PeerWord`]): a bit number, or the first of a
/// field's bits. Every mark has its bit in every build, so the layout is one for all of them.
pub mod bits {
    /// The gate on the link's sends: empty, live, owed or writing (`row_link::RowGate`), two
    /// bits.
    pub const GATE: u32 = 0;
    /// How many bits the gate's state takes.
    pub const GATE_BITS: u32 = 2;
    /// The face's link ended.
    pub const ENDED: u32 = 2;
    /// The face was asked to end.
    pub const ASKED: u32 = 3;
    /// The link's actions are placed in the face's send place.
    pub const ACTIONS_PLACED: u32 = 4;
    /// What the face's place left it owing (none, a placing, a joined link's parts), two bits.
    pub const LEFT: u32 = 5;
    /// How many bits what the place left takes.
    pub const LEFT_BITS: u32 = 2;
    /// A put holds the face's place.
    pub const PUT_HOLDS: u32 = 7;
    /// The router routes through the face.
    pub const ROUTED: u32 = 8;
    /// The router gates the face.
    pub const GATED: u32 = 9;
    /// The router routes through the face a link joined.
    pub const ROUTED_JOINED: u32 = 10;
    /// A link that joined the face was taken.
    pub const JOINED_TAKEN: u32 = 11;
    /// The face carries a joined link's sends.
    pub const CARRIED: u32 = 12;
    /// The face's owed answers spent their time.
    pub const OWED_SPENT: u32 = 13;
    /// The first bit no mark takes.
    pub const MARKS_END: u32 = 14;
    /// The first bit of the gate's generation, which takes every bit above the marks.
    pub const GENERATION: u32 = MARKS_END;
    /// How many bits the gate's generation takes.
    pub const GENERATION_BITS: u32 = u64::BITS - GENERATION;
    /// What the generation moves by with each link placed.
    pub const GENERATION_STEP: u64 = 1 << GENERATION;
}

// A link is retired and the next placed under a generation of the face's own; a generation of
// fewer than 32 bits could come round to a send's held one within a long session's links.
const _: () = assert!(bits::GENERATION_BITS >= 32);
// The marks lie side by side below the generation, none on another.
const _: () = assert!(
    bits::GATE + bits::GATE_BITS == bits::ENDED
        && bits::ASKED == bits::ENDED + 1
        && bits::ACTIONS_PLACED == bits::ASKED + 1
        && bits::LEFT == bits::ACTIONS_PLACED + 1
        && bits::PUT_HOLDS == bits::LEFT + bits::LEFT_BITS
        && bits::ROUTED == bits::PUT_HOLDS + 1
        && bits::GATED == bits::ROUTED + 1
        && bits::ROUTED_JOINED == bits::GATED + 1
        && bits::JOINED_TAKEN == bits::ROUTED_JOINED + 1
        && bits::CARRIED == bits::JOINED_TAKEN + 1
        && bits::OWED_SPENT == bits::CARRIED + 1
        && bits::MARKS_END == bits::OWED_SPENT + 1
);

/// The one word of a face's marks and its gate's generation, as the runtime's concurrency makes a
/// word ([`WordCell`]); see [`bits`].
pub struct PeerWord<W: WordCell>(W);

impl<W: WordCell> PeerWord<W> {
    /// A word with no mark, its gate empty, at the first generation.
    pub fn new() -> Self {
        Self(W::new(0))
    }

    /// Whether the mark at bit `at` is set.
    pub fn is_marked(&self, at: u32, order: Ordering) -> bool {
        self.0.load(order) & (1 << at) != 0
    }

    /// Set the mark at bit `at` where `on`, else clear it, and answer whether it was set.
    pub fn mark(&self, at: u32, on: bool, order: Ordering) -> bool {
        let bit = 1 << at;
        let mut word = self.0.load(Ordering::Relaxed);
        loop {
            let next = if on { word | bit } else { word & !bit };
            match self
                .0
                .compare_exchange(word, next, order, Ordering::Relaxed)
            {
                Ok(was) => return was & bit != 0,
                Err(now) => word = now,
            }
        }
    }

    /// The gate's generation.
    pub fn generation(&self, order: Ordering) -> u64 {
        self.0.load(order) >> bits::GENERATION
    }
}

impl<W: WordCell> Default for PeerWord<W> {
    fn default() -> Self {
        Self::new()
    }
}

/// One peer's row; see the module.
pub struct PeerRow<K: PeerParts> {
    /// The face's number, for as long as the session holds the face.
    pub id: u64,
    /// Where the face's link stands: the one state of it the session keeps.
    pub life: FaceLife,
    /// What the face's peer wrote and is owed.
    pub peer: PeerTables<K::Storage>,
    /// How the face reads its peer's Responses.
    pub replies: K::Replies,
    /// The tokens the face's lost link's peer declared are still to be retracted.
    pub retracting: bool,
    /// What the session dropped of what the peer sent since its link came up.
    pub dropped: DroppedLog,
    /// What the face's watchers are still to be told of it.
    pub told: K::Told,
    /// What the face's life left of its link, and what the engine keeps beside it.
    pub up: PeerUp<K::Up>,
    /// Which of the row's rooms hold the face's link.
    pub link: LinkStage<K::Made>,
    /// The dial under way of the face, while it dials.
    pub dial: Option<K::Dial>,
    /// The face's marks and its gate.
    pub word: PeerWord<K::Word>,
    /// The link's body, while the stage holds one.
    pub body: PeerRoom<K::Body>,
    /// The link's session, while the stage holds one.
    pub session: PeerRoom<K::Session>,
    /// The face's read slot.
    pub rx: K::Rx,
    /// The face's send place.
    pub tx: K::Tx,
    /// The face's read half.
    pub read: K::Read,
    /// What else the engine's form keeps of the face.
    pub extra: K::Extra,
}

/// The session's table of peers: a [`crate::face_table::FaceTable`] whose places each hold one
/// peer's row.
pub type PeerTable<K, S, const N: usize, M = ()> =
    crate::face_table::FaceTable<PeerRow<K>, S, N, M>;

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A word's marks are set and cleared each alone, and the generation is read above them.
    /// Turned red by a mark that reaches another's bit (`PeerWord::mark`) or a generation read
    /// from a bit a mark takes (`PeerWord::generation`).
    #[test]
    fn a_words_marks_are_each_their_own_bit_below_the_generation() {
        let word = PeerWord::<Cell<u64>>::new();
        assert!(!word.mark(bits::ENDED, true, Ordering::Relaxed));
        assert!(word.is_marked(bits::ENDED, Ordering::Relaxed));
        assert!(!word.is_marked(bits::ASKED, Ordering::Relaxed));
        assert!(
            word.mark(bits::ENDED, true, Ordering::Relaxed),
            "set before"
        );
        assert!(word.mark(bits::ENDED, false, Ordering::Relaxed));
        assert!(!word.is_marked(bits::ENDED, Ordering::Relaxed));
        assert!(!word.mark(bits::OWED_SPENT, true, Ordering::Relaxed));
        assert_eq!(
            word.generation(Ordering::Relaxed),
            0,
            "no mark is read as one"
        );
        word.0.store(
            word.0.load(Ordering::Relaxed) + bits::GENERATION_STEP,
            Ordering::Relaxed,
        );
        assert_eq!(word.generation(Ordering::Relaxed), 1);
        assert!(word.is_marked(bits::OWED_SPENT, Ordering::Relaxed));
    }

    /// The stage says which rooms hold a link: none idle or dialing, the body once made, both
    /// once placed. Turned red by a stage read to hold a room it does not.
    #[test]
    fn a_stage_holds_the_body_once_made_and_the_session_once_placed() {
        assert!(!LinkStage::<()>::Idle.holds_body());
        assert!(!LinkStage::<()>::Dialing.holds_body());
        assert!(LinkStage::Made(()).holds_body());
        assert!(!LinkStage::Made(()).holds_session());
        assert!(LinkStage::<()>::Placed.holds_body());
        assert!(LinkStage::<()>::Placed.holds_session());
    }

    /// A room is written where it lies and read back there.
    #[test]
    fn a_room_is_written_and_read_where_it_lies() {
        let room = PeerRoom::<u32>::empty();
        // SAFETY: the room is this test's alone, and is read only after it is written.
        unsafe {
            room.room().as_ptr().write(MaybeUninit::new(7));
            assert_eq!(room.room().as_ref().assume_init_read(), 7);
        }
    }
}
