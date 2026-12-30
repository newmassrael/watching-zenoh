// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the nodes of a group declared before this node heard their JOINs.
//!
//! A node's frames are read by the numbers its JOIN states, so one that comes from an address no
//! member holds is dropped. A node that stood as this one opened says its JOIN again once it read
//! this one's, and what it declares between the two is said once, to a node that cannot read it yet.
//! So the declarations of such frames are kept here for a while, and read once the node's JOIN is:
//! those whose numbers run up to the one the JOIN says comes next, in the order they came. A frame
//! lost behind them, or one no room was left for, may have taken one of them back, so with it all
//! that was kept of the node goes. The values the frames carry, the answers to what was asked and
//! their ends are not kept.
//!
//! The room is fixed and the time short ([`Unmet::outlive`]): what no JOIN follows, or many addresses
//! send, costs no more than a walk of [`FRAMES`] rows, and is dropped where the room is full.

use core::net::SocketAddr;

use crate::qos::Priority;
use crate::sn::{self, Sn};
use crate::wire_id::EntityId;

/// The runs of declarations kept at once, of every node together.
pub(crate) const FRAMES: usize = 16;

/// The bytes of those declarations, as the wire carried them.
pub(crate) const BYTES: usize = 1024;

/// A frame of the reliable channel from an address no member holds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UnmetFrame {
    /// The address it came from.
    pub(crate) src: SocketAddr,
    /// When it came, on the session's clock.
    pub(crate) now_ms: u64,
    /// The conduit it came on.
    pub(crate) priority: Priority,
    /// Its number there.
    pub(crate) sn: Sn,
    /// The last entity id the session had handed out as it came.
    pub(crate) given: EntityId,
}

/// Declarations of one node that came one behind the other.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kept {
    /// The first frame of them, but for its number: the last its conduit carried since with none
    /// missing between.
    pub(crate) frame: UnmetFrame,
    /// How many of the bytes are theirs.
    len: u16,
}

/// The declarations kept, in the order they came.
pub(crate) struct Unmet {
    /// Each run of them, the places past the last empty.
    kept: [Option<Kept>; FRAMES],
    /// Their bytes, one run's behind the other's.
    bytes: [u8; BYTES],
}

impl Unmet {
    /// Nothing kept.
    pub(crate) const fn new() -> Self {
        Self {
            kept: [None; FRAMES],
            bytes: [0; BYTES],
        }
    }

    /// Whether something of the node at `src` is kept.
    pub(crate) fn holds(&self, src: SocketAddr) -> bool {
        self.runs().any(|kept| kept.frame.src == src)
    }

    fn runs(&self) -> impl Iterator<Item = &Kept> {
        self.kept.iter().map_while(Option::as_ref)
    }

    /// What is kept of the node at `src`, in the order it came.
    pub(crate) fn of(&self, src: SocketAddr) -> impl Iterator<Item = (&Kept, &[u8])> {
        let mut rest = self.bytes.as_slice();
        self.runs()
            .map(move |kept| {
                let (bytes, behind) = rest.split_at_checked(usize::from(kept.len))?;
                rest = behind;
                Some((kept, bytes))
            })
            .map_while(|kept| kept)
            .filter(move |(kept, _)| kept.frame.src == src)
    }

    /// Let go of what `stays` refuses, the rest kept in its order.
    fn retain(&mut self, stays: impl Fn(&UnmetFrame) -> bool) {
        let (mut from, mut to, mut place) = (0usize, 0usize, 0usize);
        for at in 0..FRAMES {
            let Some(kept) = self.kept.get_mut(at).and_then(Option::take) else {
                return;
            };
            let end = from.saturating_add(usize::from(kept.len));
            if stays(&kept.frame) {
                if to != from {
                    self.bytes.copy_within(from..end, to);
                }
                to = to.saturating_add(usize::from(kept.len));
                if let Some(empty) = self.kept.get_mut(place) {
                    *empty = Some(kept);
                }
                place = place.saturating_add(1);
            }
            from = end;
        }
    }

    /// Let go of all that is kept of the node at `src`.
    pub(crate) fn forget(&mut self, src: SocketAddr) {
        self.retain(|frame| frame.src != src);
    }

    /// Let go of what came `for_ms` or longer before `now_ms`: a node says a JOIN by then, or none
    /// this one hears.
    pub(crate) fn outlive(&mut self, now_ms: u64, for_ms: u64) {
        self.retain(|frame| now_ms.saturating_sub(frame.now_ms) < for_ms);
    }

    /// Follow `frame` on the numbers of `ring`: whether what it declares is to be kept, as it is not
    /// one that came before. Where a number is missing ahead of it, what was kept of its node goes.
    pub(crate) fn follow(&mut self, frame: &UnmetFrame, ring: Sn) -> bool {
        let mut missing = false;
        for kept in self.kept.iter_mut().map_while(Option::as_mut) {
            let of = &mut kept.frame;
            if of.src != frame.src || of.priority != frame.priority {
                continue;
            }
            if sn::consecutive(ring, of.sn, frame.sn) {
                of.sn = frame.sn;
            } else if sn::precedes(ring, of.sn, frame.sn) {
                missing = true;
            } else {
                return false;
            }
        }
        if missing {
            self.forget(frame.src);
        }
        true
    }

    /// Keep `record`, a declaration `frame` carries, behind what is kept: `false` where there is no
    /// room for it.
    #[must_use]
    pub(crate) fn keep(&mut self, frame: &UnmetFrame, record: &[u8]) -> bool {
        let used = self.runs().fold(0usize, |used, kept| {
            used.saturating_add(usize::from(kept.len))
        });
        let runs = self.runs().count();
        let Some(room) = self
            .bytes
            .get_mut(used..)
            .and_then(|room| room.get_mut(..record.len()))
        else {
            return false;
        };
        let Ok(len) = u16::try_from(record.len()) else {
            return false;
        };
        let last = runs
            .checked_sub(1)
            .and_then(|last| self.kept.get_mut(last)?.as_mut())
            .filter(|kept| {
                let of = &kept.frame;
                (of.src, of.priority, of.sn, of.given)
                    == (frame.src, frame.priority, frame.sn, frame.given)
            });
        if let Some(last) = last {
            last.len = last.len.saturating_add(len);
        } else if let Some(empty) = self.kept.get_mut(runs) {
            *empty = Some(Kept { frame: *frame, len });
        } else {
            return false;
        }
        room.copy_from_slice(record);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    const RING: Sn = 0xff;
    const NODE: u8 = 1;

    fn at(node: u8) -> SocketAddr {
        SocketAddr::from(([10, 0, 0, node], 7447))
    }

    fn frame(node: u8, sn: Sn, now_ms: u64) -> UnmetFrame {
        UnmetFrame {
            src: at(node),
            now_ms,
            priority: Priority::DEFAULT,
            sn,
            given: 7,
        }
    }

    /// Follow and keep one frame that carries `record`.
    fn say(unmet: &mut Unmet, frame: UnmetFrame, record: &[u8]) -> bool {
        unmet.follow(&frame, RING) && unmet.keep(&frame, record)
    }

    /// What is kept of `node`: the last number of each run and its bytes.
    fn kept(unmet: &Unmet, node: u8) -> Vec<(Sn, Vec<u8>)> {
        unmet
            .of(at(node))
            .map(|(kept, bytes)| (kept.frame.sn, bytes.to_vec()))
            .collect()
    }

    /// The runs of several nodes are kept in the order they came, each read apart, and one let go of
    /// leaves the others' bytes. Turned red by a run let go of whose bytes stay (`Unmet::retain`).
    #[test]
    fn each_nodes_declarations_are_kept_in_their_order() {
        let mut unmet = Unmet::new();
        assert!(say(&mut unmet, frame(1, 254, 0), b"one"));
        assert!(say(&mut unmet, frame(2, 4, 0), b"two"));
        assert!(say(&mut unmet, frame(1, 255, 0), b"three"));
        assert!(say(&mut unmet, frame(1, 0, 0), b"four"));
        assert_eq!(
            kept(&unmet, 1),
            [(0, b"one".to_vec()), (0, b"threefour".to_vec()),],
            "across the ring's seam"
        );
        assert_eq!(kept(&unmet, 2), [(4, b"two".to_vec())]);
        unmet.forget(at(1));
        assert!(!unmet.holds(at(1)));
        assert_eq!(kept(&unmet, 2), [(4, b"two".to_vec())]);
        assert!(say(&mut unmet, frame(3, 9, 0), b"five"));
        assert_eq!(kept(&unmet, 3), [(9, b"five".to_vec())]);
    }

    /// A frame that declares nothing moves its node's number on, a number missing lets go of what
    /// came before it, and a frame that came before is not kept again. Turned red by a gap passed
    /// over (`Unmet::follow`).
    #[test]
    fn a_number_missing_lets_go_of_what_came_before_it() {
        let mut unmet = Unmet::new();
        assert!(say(&mut unmet, frame(NODE, 1, 0), b"one"));
        assert!(unmet.follow(&frame(NODE, 2, 0), RING));
        assert_eq!(kept(&unmet, NODE), [(2, b"one".to_vec())], "CONTROL");
        assert!(!unmet.follow(&frame(NODE, 2, 0), RING), "said again");
        assert!(!unmet.follow(&frame(NODE, 1, 0), RING), "late");
        assert!(say(&mut unmet, frame(NODE, 4, 0), b"four"));
        assert_eq!(kept(&unmet, NODE), [(4, b"four".to_vec())]);
    }

    /// Declarations another id was handed out between are told apart, as a subscriber declared
    /// between them heard the first of them by its history. Turned red by a run that takes both
    /// (`Unmet::keep`).
    #[test]
    fn declarations_an_entity_was_declared_between_are_runs_of_their_own() {
        let mut unmet = Unmet::new();
        assert!(say(&mut unmet, frame(NODE, 1, 0), b"one"));
        let since = UnmetFrame {
            given: 8,
            ..frame(NODE, 2, 0)
        };
        assert!(say(&mut unmet, since, b"two"));
        let given: Vec<_> = unmet
            .of(at(NODE))
            .map(|(kept, _)| kept.frame.given)
            .collect();
        assert_eq!(given, [7, 8]);
    }

    /// What came as long before as is said goes, and what came since stays. Turned red by a flood
    /// kept for good (`Unmet::outlive`).
    #[test]
    fn what_no_join_follows_is_let_go_of() {
        let mut unmet = Unmet::new();
        assert!(say(&mut unmet, frame(1, 1, 1_000), b"one"));
        assert!(say(&mut unmet, frame(2, 1, 1_001), b"two"));
        unmet.outlive(1_999, 1_000);
        assert!(unmet.holds(at(1)), "CONTROL");
        unmet.outlive(2_000, 1_000);
        assert!(!unmet.holds(at(1)));
        assert_eq!(kept(&unmet, 2), [(1, b"two".to_vec())]);
    }

    /// Full of bytes or of runs, the next declaration is refused and what is kept stands. Turned red
    /// by a write past the room (`Unmet::keep`).
    #[test]
    fn what_finds_no_room_is_refused() {
        let mut unmet = Unmet::new();
        assert!(say(&mut unmet, frame(1, 1, 0), &vec![1; BYTES - 1]));
        assert!(!say(&mut unmet, frame(2, 1, 0), b"no"));
        assert!(say(&mut unmet, frame(2, 1, 0), b"y"));
        assert!(!say(&mut unmet, frame(3, 1, 0), b"n"));
        assert_eq!(kept(&unmet, 2), [(1, b"y".to_vec())]);
        let mut unmet = Unmet::new();
        for node in 1..=FRAMES as u8 {
            assert!(say(&mut unmet, frame(node, 1, 0), b"one"));
        }
        assert!(!say(&mut unmet, frame(99, 1, 0), b"one"));
        assert!(unmet.holds(at(FRAMES as u8)));
    }
}
