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
//! The room is no place of its own: it is one of the session's chain buffers, borrowed as the first
//! declaration is kept and given back with the last (`crate::face_rejoin::MemberRejoin`), so a group
//! whose nodes all stand holds none. It is short of [`ROOM`] bytes and each declaration stays no
//! longer than one JOIN interval ([`Unmet::outlive`]): what no JOIN follows, or many addresses send,
//! costs no more than a walk of one buffer, and is dropped where the buffer is full.

use core::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};

use crate::qos::Priority;
use crate::sn::{self, Sn};
use crate::wire_id::EntityId;

/// The most bytes of a borrowed buffer that are used, the heads of the runs among them.
pub(crate) const ROOM: usize = 2048;

/// The bytes ahead of the runs, which say how many bytes the runs take.
const USED: usize = 2;

/// The words of a run's head: its frame's and how many bytes of declarations follow it.
const WORDS: usize = 7;

/// The bytes they take.
const HEAD: usize = 8 * WORDS;

/// A frame of the reliable channel from an address no member holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnmetFrame {
    /// The address it came from.
    pub(crate) src: SocketAddr,
    /// Until when what it declares is kept, on the session's clock: a node says a JOIN by then, or
    /// none this one hears.
    pub(crate) until_ms: u64,
    /// The conduit it came on.
    pub(crate) priority: Priority,
    /// Its number there. Of a run kept, the last its conduit carried since with none missing between.
    pub(crate) sn: Sn,
    /// The last entity id the session had handed out as it came.
    pub(crate) given: EntityId,
}

/// The head of a run of `len` bytes of declarations `frame` carried, a length within a room.
fn encode(frame: &UnmetFrame, len: usize) -> [u64; WORDS] {
    let (ip, flow, scope, v6) = match frame.src {
        SocketAddr::V4(at) => (at.ip().to_ipv6_mapped(), 0, 0, 0),
        SocketAddr::V6(at) => (*at.ip(), at.flowinfo(), at.scope_id(), 1),
    };
    let ip = u128::from(ip);
    let len = u16::try_from(len).unwrap_or(u16::MAX);
    [
        frame.until_ms,
        sn::to_wire(frame.sn),
        u64::from(frame.given) | u64::from(len) << 32 | u64::from(frame.src.port()) << 48,
        (ip >> 64) as u64,
        ip as u64,
        u64::from(flow) | u64::from(scope) << 32,
        v6 | u64::from(frame.priority.wire_byte()) << 8,
    ]
}

/// The frame of the run whose head is `head`, and how many bytes its declarations take ([`encode`]).
fn decode(head: &[u64; WORDS]) -> Option<(UnmetFrame, usize)> {
    let [until_ms, number, sizes, high, low, way, rest] = *head;
    let ip = Ipv6Addr::from(u128::from(high) << 64 | u128::from(low));
    let (len, port) = ((sizes >> 32) as u16, (sizes >> 48) as u16);
    let src = if rest & 1 == 0 {
        SocketAddr::new(IpAddr::V4(ip.to_ipv4_mapped()?), port)
    } else {
        SocketAddr::V6(SocketAddrV6::new(ip, port, way as u32, (way >> 32) as u32))
    };
    let frame = UnmetFrame {
        src,
        until_ms,
        priority: Priority::from_wire((rest >> 8) as u8),
        sn: sn::from_wire(number),
        given: sizes as EntityId,
    };
    Some((frame, usize::from(len)))
}

/// The bytes of the runs `room` holds.
fn used(room: &[u8]) -> &[u8] {
    room.split_first_chunk::<USED>()
        .and_then(|(used, runs)| runs.get(..usize::from(u16::from_le_bytes(*used))))
        .unwrap_or_default()
}

/// The run `at` bytes into those of `room`: its frame and its declarations.
#[inline(never)]
fn run_at(room: &[u8], at: usize) -> Option<(UnmetFrame, &[u8])> {
    let (head, behind) = used(room).get(at..)?.split_first_chunk::<HEAD>()?;
    let mut words = [0; WORDS];
    for (word, bytes) in words.iter_mut().zip(head.as_chunks::<8>().0) {
        *word = u64::from_le_bytes(*bytes);
    }
    let (frame, len) = decode(&words)?;
    Some((frame, behind.get(..len)?))
}

/// Where a run of `len` bytes of declarations that is `at` ends.
const fn past(at: usize, len: usize) -> usize {
    at.saturating_add(HEAD).saturating_add(len)
}

/// Every run `room` holds, in the order they came.
fn runs(room: &[u8]) -> impl Iterator<Item = (UnmetFrame, &[u8])> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let run = run_at(room, at)?;
        at = past(at, run.1.len());
        Some(run)
    })
}

/// When the first of what `room` keeps is let go of: `None` where it keeps nothing. Each is kept as
/// long as another, so the first that came is the first to go.
pub(crate) fn due_ms(room: &[u8]) -> Option<u64> {
    runs(room).next().map(|(frame, _)| frame.until_ms)
}

/// The declarations kept, in the order they came, in the room borrowed for them: runs of those of
/// one node that came one behind the other, each behind its head.
pub(crate) struct Unmet<'a> {
    room: &'a mut [u8],
}

impl<'a> Unmet<'a> {
    /// Write `room` as one that keeps nothing: whether it is long enough to keep anything.
    pub(crate) fn begin(room: &mut [u8]) -> bool {
        let long = room.len() > past(USED, 0);
        Unmet::over(room).set_used(0);
        long
    }

    /// What `room` keeps, begun as [`Self::begin`] does.
    pub(crate) fn over(room: &'a mut [u8]) -> Self {
        Self { room }
    }

    fn set_used(&mut self, used: usize) {
        if let Some((to, _)) = self.room.split_first_chunk_mut::<USED>() {
            *to = u16::try_from(used).unwrap_or(0).to_le_bytes();
        }
    }

    /// The `len` bytes `at` bytes into the runs; `None` where they do not fit.
    fn place(&mut self, at: usize, len: usize) -> Option<&mut [u8]> {
        let runs = self.room.get_mut(USED..)?;
        runs.get_mut(at..)?.get_mut(..len)
    }

    /// Write the head of the run `at` bytes into the runs, of `len` bytes of declarations `frame`
    /// carried: `false`, nothing written, where it does not fit.
    #[inline(never)]
    fn put_head(&mut self, at: usize, frame: &UnmetFrame, len: usize) -> bool {
        let Some(to) = self.place(at, HEAD) else {
            return false;
        };
        for (to, word) in to.as_chunks_mut::<8>().0.iter_mut().zip(encode(frame, len)) {
            *to = word.to_le_bytes();
        }
        true
    }

    /// Whether something of the node at `src` is kept.
    pub(crate) fn holds(&self, src: SocketAddr) -> bool {
        self.of(src).next().is_some()
    }

    /// What is kept of the node at `src`, in the order it came.
    pub(crate) fn of(&self, src: SocketAddr) -> impl Iterator<Item = (UnmetFrame, &[u8])> {
        runs(self.room).filter(move |(frame, _)| frame.src == src)
    }

    /// Let go of what `stays` refuses, the rest kept in its order.
    #[inline(never)]
    fn retain(&mut self, stays: &dyn Fn(&UnmetFrame) -> bool) {
        let (mut from, mut to) = (0, 0);
        while let Some((frame, records)) = run_at(self.room, from) {
            let end = past(from, records.len());
            if stays(&frame) {
                if to != from {
                    let run = USED.saturating_add(from)..USED.saturating_add(end);
                    self.room.copy_within(run, USED.saturating_add(to));
                }
                to = to.saturating_add(end.saturating_sub(from));
            }
            from = end;
        }
        self.set_used(to);
    }

    /// Let go of all that is kept of the node at `src`.
    pub(crate) fn forget(&mut self, src: SocketAddr) {
        self.retain(&|frame| frame.src != src);
    }

    /// Let go of what is kept until `now_ms` or sooner.
    pub(crate) fn outlive(&mut self, now_ms: u64) {
        self.retain(&|frame| now_ms < frame.until_ms);
    }

    /// Follow `frame` on the numbers of `ring`: whether what it declares is to be kept, as it is not
    /// one that came before. Where a number is missing ahead of it, what was kept of its node goes.
    pub(crate) fn follow(&mut self, frame: &UnmetFrame, ring: Sn) -> bool {
        let (mut at, mut missing) = (0, false);
        while let Some((of, records)) = run_at(self.room, at) {
            let (head_at, len) = (at, records.len());
            at = past(at, len);
            if of.src != frame.src || of.priority != frame.priority {
                continue;
            }
            if sn::consecutive(ring, of.sn, frame.sn) {
                let of = UnmetFrame { sn: frame.sn, ..of };
                self.put_head(head_at, &of, len);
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
        // The last run, where it is of the same frame or of one right behind it.
        let (mut at, mut last) = (0, None);
        while let Some((of, records)) = run_at(self.room, at) {
            let same = (of.src, of.priority, of.sn, of.given)
                == (frame.src, frame.priority, frame.sn, frame.given);
            last = same.then_some((at, of, records.len()));
            at = past(at, records.len());
        }
        let (head_at, of, held) = last.unwrap_or((at, *frame, 0));
        let end = past(head_at, held);
        let len = held.saturating_add(record.len());
        let Some(to) = self.place(end, record.len()) else {
            return false;
        };
        to.copy_from_slice(record);
        let kept = self.put_head(head_at, &of, len);
        if kept {
            self.set_used(past(head_at, len));
        }
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::net::Ipv4Addr;

    const RING: Sn = 0xff;
    const NODE: u8 = 1;
    /// Until when each frame of these tests is kept, but for those that say.
    const UNTIL_MS: u64 = 1_000;

    fn at(node: u8) -> SocketAddr {
        SocketAddr::from(([10, 0, 0, node], 7447))
    }

    fn frame(node: u8, sn: Sn, until_ms: u64) -> UnmetFrame {
        UnmetFrame {
            src: at(node),
            until_ms,
            priority: Priority::DEFAULT,
            sn,
            given: 7,
        }
    }

    /// Follow and keep one frame that carries `record`.
    fn say(unmet: &mut Unmet<'_>, frame: UnmetFrame, record: &[u8]) -> bool {
        unmet.follow(&frame, RING) && unmet.keep(&frame, record)
    }

    /// What is kept of `node`: the last number of each run and its bytes.
    fn kept(unmet: &Unmet<'_>, node: u8) -> Vec<(Sn, Vec<u8>)> {
        unmet
            .of(at(node))
            .map(|(frame, bytes)| (frame.sn, bytes.to_vec()))
            .collect()
    }

    /// A room of `len` bytes another used before, begun.
    fn room(len: usize) -> Vec<u8> {
        let mut room = vec![0xa5; len];
        assert!(Unmet::begin(&mut room));
        room
    }

    /// The runs of several nodes are kept in the order they came, each read apart, and one let go of
    /// leaves the others' bytes. Turned red by a run let go of whose bytes stay (`Unmet::retain`).
    #[test]
    fn each_nodes_declarations_are_kept_in_their_order() {
        let mut room = room(ROOM);
        let mut unmet = Unmet::over(&mut room);
        assert!(
            !unmet.holds(at(1)),
            "CONTROL: nothing of what used it before"
        );
        assert!(say(&mut unmet, frame(1, 254, UNTIL_MS), b"one"));
        assert!(say(&mut unmet, frame(2, 4, UNTIL_MS), b"two"));
        assert!(say(&mut unmet, frame(1, 255, UNTIL_MS), b"three"));
        assert!(say(&mut unmet, frame(1, 0, UNTIL_MS), b"four"));
        assert_eq!(
            kept(&unmet, 1),
            [(0, b"one".to_vec()), (0, b"threefour".to_vec()),],
            "across the ring's seam"
        );
        assert_eq!(kept(&unmet, 2), [(4, b"two".to_vec())]);
        unmet.forget(at(1));
        assert!(!unmet.holds(at(1)));
        assert_eq!(kept(&unmet, 2), [(4, b"two".to_vec())]);
        assert!(say(&mut unmet, frame(3, 9, UNTIL_MS), b"five"));
        assert_eq!(kept(&unmet, 3), [(9, b"five".to_vec())]);
    }

    /// A frame that declares nothing moves its node's number on, a number missing lets go of what
    /// came before it, and a frame that came before is not kept again. Turned red by a gap passed
    /// over (`Unmet::follow`).
    #[test]
    fn a_number_missing_lets_go_of_what_came_before_it() {
        let mut room = room(ROOM);
        let mut unmet = Unmet::over(&mut room);
        assert!(say(&mut unmet, frame(NODE, 1, UNTIL_MS), b"one"));
        assert!(unmet.follow(&frame(NODE, 2, UNTIL_MS), RING));
        assert_eq!(kept(&unmet, NODE), [(2, b"one".to_vec())], "CONTROL");
        assert!(!unmet.follow(&frame(NODE, 2, UNTIL_MS), RING), "said again");
        assert!(!unmet.follow(&frame(NODE, 1, UNTIL_MS), RING), "late");
        assert!(say(&mut unmet, frame(NODE, 4, UNTIL_MS), b"four"));
        assert_eq!(kept(&unmet, NODE), [(4, b"four".to_vec())]);
    }

    /// Declarations another id was handed out between are told apart, as a subscriber declared
    /// between them heard the first of them by its history. Turned red by a run that takes both
    /// (`Unmet::keep`).
    #[test]
    fn declarations_an_entity_was_declared_between_are_runs_of_their_own() {
        let mut room = room(ROOM);
        let mut unmet = Unmet::over(&mut room);
        assert!(say(&mut unmet, frame(NODE, 1, UNTIL_MS), b"one"));
        let since = UnmetFrame {
            given: 8,
            ..frame(NODE, 2, UNTIL_MS)
        };
        assert!(say(&mut unmet, since, b"two"));
        let given: Vec<_> = unmet.of(at(NODE)).map(|(frame, _)| frame.given).collect();
        assert_eq!(given, [7, 8]);
    }

    /// What is kept until the time it is judged at goes, what is kept longer stays, and the first to
    /// go is the first due. Turned red by a flood kept for good (`Unmet::outlive`).
    #[test]
    fn what_no_join_follows_is_let_go_of() {
        let mut room = room(ROOM);
        assert_eq!(due_ms(&room), None, "CONTROL: nothing is due");
        let mut unmet = Unmet::over(&mut room);
        assert!(say(&mut unmet, frame(1, 1, 2_000), b"one"));
        assert!(say(&mut unmet, frame(2, 1, 2_001), b"two"));
        unmet.outlive(1_999);
        assert!(unmet.holds(at(1)), "CONTROL");
        assert_eq!(due_ms(unmet.room), Some(2_000));
        unmet.outlive(2_000);
        assert!(!unmet.holds(at(1)));
        assert_eq!(kept(&unmet, 2), [(1, b"two".to_vec())]);
        assert_eq!(due_ms(&room), Some(2_001));
    }

    /// Where the bytes run out the next declaration is refused and what is kept stands, and a room
    /// too short for a run is none. Turned red by a write past the room (`Unmet::keep`).
    #[test]
    fn what_finds_no_room_is_refused() {
        const TWO: usize = USED + 2 * HEAD + 4;
        let mut room = room(TWO);
        let mut unmet = Unmet::over(&mut room);
        assert!(say(&mut unmet, frame(1, 1, UNTIL_MS), b"one"));
        assert!(!say(&mut unmet, frame(2, 1, UNTIL_MS), b"no"));
        assert!(say(&mut unmet, frame(2, 1, UNTIL_MS), b"y"));
        assert!(
            !say(&mut unmet, frame(2, 2, UNTIL_MS), b"n"),
            "in a run held"
        );
        assert!(!say(&mut unmet, frame(3, 1, UNTIL_MS), b""));
        assert_eq!(kept(&unmet, 1), [(1, b"one".to_vec())]);
        assert_eq!(kept(&unmet, 2), [(2, b"y".to_vec())]);
        assert!(!Unmet::begin(&mut [0; USED + HEAD]));
        assert!(!Unmet::begin(&mut []));
    }

    /// Every word of a frame is read back as it was kept, an address of either family with its scope.
    /// Turned red by a field left out of a run's head (`encode`).
    #[test]
    fn a_frame_is_read_back_as_it_was_kept() {
        let v6 = SocketAddrV6::new(Ipv6Addr::new(0xfe80, 0, 0, 0, 1, 2, 3, 4), 7_446, 5, 6);
        let mapped = SocketAddrV6::new(Ipv4Addr::new(10, 0, 0, NODE).to_ipv6_mapped(), 7_447, 0, 0);
        for src in [at(NODE), v6.into(), mapped.into()] {
            let kept = UnmetFrame {
                src,
                until_ms: u64::MAX - 1,
                priority: Priority::RealTime,
                sn: 0x0123_4567,
                given: EntityId::MAX - 2,
            };
            assert_eq!(decode(&encode(&kept, 513)), Some((kept, 513)));
        }
    }
}
