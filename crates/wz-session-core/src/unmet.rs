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
//! longer than one JOIN interval ([`Unmet::let_go`]): what no JOIN follows, or many addresses send,
//! costs no more than a walk of one buffer, and is dropped where the buffer is full.

use core::net::SocketAddr;

use crate::qos::Priority;
use crate::sn::{self, Sn};
use crate::wire_id::EntityId;

/// The most bytes of a borrowed buffer that are used, the heads of the runs among them.
pub(crate) const ROOM: usize = 2048;

/// The bytes ahead of the runs, which say how many bytes the runs take.
const USED: usize = 2;

/// The words a frame is kept as.
const WORDS: usize = 6;

/// The bytes ahead of a run's declarations: its frame's words, and how many bytes of declarations
/// follow.
const HEAD: usize = 8 * WORDS + 2;

/// A frame of the reliable channel from an address no member holds, or the node it came from alone
/// ([`Self::node`]), as the words a run's head keeps of it: until when what it declares is kept, its
/// number, the last entity id the session had handed out as it came with its port, its address's
/// family and its priority above it, the address, and an IPv6 one's flow and scope.
// The words and no address: a run is asked for its node as each frame is followed, kept and let go of,
// and an address made anew of a head is one more to compare by its family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnmetFrame([u64; WORDS]);

impl UnmetFrame {
    /// The node at `src`, as of a frame that says nothing.
    // Out of line: asked of a frame kept and of a JOIN read, and of each once.
    #[inline(never)]
    pub(crate) fn node(src: SocketAddr) -> Self {
        let (ip, way, v6) = match src {
            SocketAddr::V4(at) => (at.ip().to_ipv6_mapped(), 0, 0),
            SocketAddr::V6(at) => {
                let way = u64::from(at.flowinfo()) | u64::from(at.scope_id()) << 32;
                (*at.ip(), way, 1 << 48)
            }
        };
        let ip = u128::from(ip);
        let port = u64::from(src.port()) << 32;
        Self([0, 0, port | v6, (ip >> 64) as u64, ip as u64, way])
    }

    /// The frame from `src` that carries the number `sn` of the conduit of `priority`, what it declares
    /// kept until `until_ms` on the session's clock: a node says a JOIN by then, or none this one
    /// hears. `given` is the last entity id the session had handed out as it came.
    pub(crate) fn new(
        src: SocketAddr,
        until_ms: u64,
        priority: Priority,
        sn: Sn,
        given: EntityId,
    ) -> Self {
        let Self([_, _, node, high, low, way]) = Self::node(src);
        let conduit = node | u64::from(priority.wire_byte()) << 56;
        let given = u64::from(given);
        Self([until_ms, sn::to_wire(sn), conduit | given, high, low, way])
    }

    /// Until when what it declares is kept.
    fn until_ms(&self) -> u64 {
        let Self([until_ms, ..]) = *self;
        until_ms
    }

    /// Its number. Of a run kept, the last its conduit carried since with none missing between.
    pub(crate) fn sn(&self) -> Sn {
        let Self([_, sn, ..]) = *self;
        sn::from_wire(sn)
    }

    /// The conduit it came on.
    pub(crate) fn priority(&self) -> Priority {
        let Self([_, _, conduit, ..]) = *self;
        Priority::from_wire((conduit >> 56) as u8)
    }

    /// The last entity id the session had handed out as it came.
    pub(crate) fn given(&self) -> EntityId {
        let Self([_, _, conduit, ..]) = *self;
        conduit as EntityId
    }

    /// What differs between it and `other` of the node they came from and, above that, the priority: 0
    /// where one conduit carried both.
    fn apart(&self, other: &Self) -> u64 {
        let Self([_, _, conduit, high, low, way]) = *self;
        let Self([_, _, as_conduit, as_high, as_low, as_way]) = *other;
        let address = high ^ as_high | low ^ as_low | way ^ as_way;
        (conduit ^ as_conduit) >> 32 | u64::from(address != 0)
    }

    /// Whether one conduit of one node carried it and `other`.
    fn of_conduit(&self, other: &Self) -> bool {
        self.apart(other) == 0
    }

    /// Whether it came from the node `other` did.
    fn of_node(&self, other: &Self) -> bool {
        self.apart(other) << 40 == 0
    }

    /// This one with the number of `other`, which its conduit carried since.
    fn moved_on(self, other: &Self) -> Self {
        let Self([until_ms, _, conduit, high, low, way]) = self;
        let Self([_, sn, ..]) = *other;
        Self([until_ms, sn, conduit, high, low, way])
    }

    /// Whether a run whose frame this is goes on with what `other` declares: one of the same conduit and
    /// number, with no entity declared between.
    fn goes_on(&self, other: &Self) -> bool {
        let (Self([_, of @ ..]), Self([_, with @ ..])) = (self, other);
        of == with
    }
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
    let (kept, len) = head.as_chunks::<8>();
    let mut words = [0; WORDS];
    for (word, bytes) in words.iter_mut().zip(kept) {
        *word = u64::from_le_bytes(*bytes);
    }
    let len = u16::from_le_bytes(*len.first_chunk()?);
    Some((UnmetFrame(words), behind.get(..usize::from(len))?))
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
    run_at(room, 0).map(|(frame, _)| frame.until_ms())
}

/// Whether `room` keeps nothing.
pub(crate) fn keeps_nothing(room: &[u8]) -> bool {
    used(room).is_empty()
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
        let to = self.place(at, HEAD).and_then(<[u8]>::first_chunk_mut);
        let Some(to) = to else {
            return false;
        };
        let to: &mut [u8; HEAD] = to;
        let (words, behind) = to.as_chunks_mut::<8>();
        for (to, word) in words.iter_mut().zip(frame.0) {
            *to = word.to_le_bytes();
        }
        if let Some(to) = behind.first_chunk_mut() {
            *to = u16::try_from(len).unwrap_or(u16::MAX).to_le_bytes();
        }
        true
    }

    /// What is kept of the node `node` came from, in the order it came.
    pub(crate) fn of<'s>(
        &'s self,
        node: &'s UnmetFrame,
    ) -> impl Iterator<Item = (UnmetFrame, &'s [u8])> {
        runs(self.room).filter(|(frame, _)| frame.of_node(node))
    }

    /// Let go of what is kept until `now_ms` or sooner, and of all that is kept of the node `gone` came
    /// from, the rest kept in its order.
    #[inline(never)]
    pub(crate) fn let_go(&mut self, now_ms: u64, gone: Option<&UnmetFrame>) {
        let (mut from, mut to) = (0, 0);
        while let Some((frame, records)) = run_at(self.room, from) {
            let end = past(from, records.len());
            if now_ms < frame.until_ms() && !gone.is_some_and(|gone| frame.of_node(gone)) {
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

    /// Follow `frame`, read at `now_ms`, on the numbers of `ring`: whether what it declares is to be
    /// kept, as it is not one that came before. What was kept until then goes first, and where a number
    /// is missing ahead of the frame, what was kept of its node.
    pub(crate) fn follow(&mut self, frame: &UnmetFrame, ring: Sn, now_ms: u64) -> bool {
        self.let_go(now_ms, None);
        let (mut at, mut missing) = (0, false);
        while let Some((of, records)) = run_at(self.room, at) {
            let (head_at, len) = (at, records.len());
            at = past(at, len);
            if !of.of_conduit(frame) {
                continue;
            }
            if sn::consecutive(ring, of.sn(), frame.sn()) {
                self.put_head(head_at, &of.moved_on(frame), len);
            } else if sn::precedes(ring, of.sn(), frame.sn()) {
                missing = true;
            } else {
                return false;
            }
        }
        if missing {
            self.let_go(now_ms, Some(frame));
        }
        true
    }

    /// Keep `record`, a declaration `frame` carries, behind what is kept: `false` where there is no
    /// room for it.
    #[must_use]
    pub(crate) fn keep(&mut self, frame: &UnmetFrame, record: &[u8]) -> bool {
        let (mut at, mut last) = (0, 0);
        while let Some((_, records)) = run_at(self.room, at) {
            last = at;
            at = past(at, records.len());
        }
        let (head_at, of, held) = match run_at(self.room, last) {
            Some((of, records)) if of.goes_on(frame) => (last, of, records.len()),
            _ => (at, *frame, 0),
        };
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
    use core::net::{Ipv4Addr, Ipv6Addr, SocketAddrV6};

    const RING: Sn = 0xff;
    const NODE: u8 = 1;
    /// Until when each frame of these tests is kept, but for those that say.
    const UNTIL_MS: u64 = 1_000;

    fn at(node: u8) -> SocketAddr {
        SocketAddr::from(([10, 0, 0, node], 7447))
    }

    fn frame(node: u8, sn: Sn, until_ms: u64) -> UnmetFrame {
        UnmetFrame::new(at(node), until_ms, Priority::DEFAULT, sn, 7)
    }

    /// Follow and keep one frame that carries `record`.
    fn say(unmet: &mut Unmet<'_>, frame: UnmetFrame, record: &[u8]) -> bool {
        unmet.follow(&frame, RING, 0) && unmet.keep(&frame, record)
    }

    /// What is kept of `node`: the last number of each run and its bytes.
    fn kept(unmet: &Unmet<'_>, node: u8) -> Vec<(Sn, Vec<u8>)> {
        unmet
            .of(&UnmetFrame::node(at(node)))
            .map(|(frame, bytes)| (frame.sn(), bytes.to_vec()))
            .collect()
    }

    /// Whether something is kept of `node`.
    fn holds(unmet: &Unmet<'_>, node: u8) -> bool {
        !kept(unmet, node).is_empty()
    }

    /// A room of `len` bytes another used before, begun.
    fn room(len: usize) -> Vec<u8> {
        let mut room = vec![0xa5; len];
        assert!(Unmet::begin(&mut room));
        room
    }

    /// The runs of several nodes are kept in the order they came, each read apart, and one let go of
    /// leaves the others' bytes. Turned red by a run let go of whose bytes stay (`Unmet::let_go`).
    #[test]
    fn each_nodes_declarations_are_kept_in_their_order() {
        let mut room = room(ROOM);
        let mut unmet = Unmet::over(&mut room);
        assert!(!holds(&unmet, 1), "CONTROL: nothing of what used it before");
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
        unmet.let_go(0, Some(&UnmetFrame::node(at(1))));
        assert!(!holds(&unmet, 1));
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
        assert!(unmet.follow(&frame(NODE, 2, UNTIL_MS), RING, 0));
        assert_eq!(kept(&unmet, NODE), [(2, b"one".to_vec())], "CONTROL");
        assert!(
            !unmet.follow(&frame(NODE, 2, UNTIL_MS), RING, 0),
            "said again"
        );
        assert!(!unmet.follow(&frame(NODE, 1, UNTIL_MS), RING, 0), "late");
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
        let since = UnmetFrame::new(at(NODE), UNTIL_MS, Priority::DEFAULT, 2, 8);
        assert!(say(&mut unmet, since, b"two"));
        let given: Vec<_> = unmet
            .of(&UnmetFrame::node(at(NODE)))
            .map(|(frame, _)| frame.given())
            .collect();
        assert_eq!(given, [7, 8]);
    }

    /// What is kept until the time it is judged at goes, what is kept longer stays, and the first to
    /// go is the first due. Turned red by a flood kept for good (`Unmet::let_go`).
    #[test]
    fn what_no_join_follows_is_let_go_of() {
        let mut room = room(ROOM);
        assert_eq!(due_ms(&room), None, "CONTROL: nothing is due");
        let mut unmet = Unmet::over(&mut room);
        assert!(say(&mut unmet, frame(1, 1, 2_000), b"one"));
        assert!(say(&mut unmet, frame(2, 1, 2_001), b"two"));
        unmet.let_go(1_999, None);
        assert!(holds(&unmet, 1), "CONTROL");
        assert_eq!(due_ms(unmet.room), Some(2_000));
        unmet.let_go(2_000, None);
        assert!(!holds(&unmet, 1));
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

    /// Every word of a frame is read back as it was kept, whatever family its address is of. Turned red
    /// by a word of a run's head that covers another (`UnmetFrame::new`), or left out of it
    /// (`Unmet::put_head`).
    #[test]
    fn a_frame_is_read_back_as_it_was_kept() {
        let v6 = SocketAddrV6::new(Ipv6Addr::new(0xfe80, 0, 0, 0, 1, 2, 3, 4), 7_446, 5, 6);
        for src in [at(NODE), v6.into()] {
            let given = EntityId::MAX - 2;
            let frame =
                UnmetFrame::new(src, u64::MAX - 1, Priority::Background, 0x0123_4567, given);
            let mut room = room(ROOM);
            let mut unmet = Unmet::over(&mut room);
            assert!(unmet.keep(&frame, &[7; 513]));
            let node = UnmetFrame::node(src);
            let runs: Vec<_> = unmet.of(&node).collect();
            assert_eq!(runs, [(frame, &[7; 513][..])]);
            assert_eq!(frame.until_ms(), u64::MAX - 1);
            assert_eq!(frame.priority(), Priority::Background);
            assert_eq!(frame.sn(), 0x0123_4567);
            assert_eq!(frame.given(), given);
        }
    }

    /// A node is told by its whole address: its port, its family, an IPv6 one's flow and scope with it.
    /// Of one node, each priority is a conduit of its own, whose numbers are followed apart, and what a
    /// number missing on one lets go of is all that was kept of the node. Turned red by a word left out
    /// of what two frames are told apart by (`UnmetFrame::apart`).
    #[test]
    fn a_node_is_its_whole_address_and_a_conduit_its_priority() {
        let ip = Ipv4Addr::new(10, 0, 0, NODE).to_ipv6_mapped();
        let far = Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1);
        let nodes: [SocketAddr; 7] = [
            at(NODE),
            at(2),
            SocketAddr::new(at(NODE).ip(), 7_448),
            SocketAddrV6::new(ip, 7_447, 0, 0).into(),
            SocketAddrV6::new(far, 7_447, 0, 0).into(),
            SocketAddrV6::new(far, 7_447, 1, 0).into(),
            SocketAddrV6::new(far, 7_447, 0, 1).into(),
        ];
        let said = |src, priority, sn| UnmetFrame::new(src, UNTIL_MS, priority, sn, 7);
        for (n, one) in nodes.into_iter().enumerate() {
            for (m, other) in nodes.into_iter().enumerate() {
                let (one, other) = (
                    said(one, Priority::Data, 1),
                    said(other, Priority::DataLow, 1),
                );
                assert_eq!(one.of_node(&other), n == m, "{n} and {m}");
                assert!(!one.of_conduit(&other), "{n} and {m}");
            }
        }

        let mut room = room(ROOM);
        let mut unmet = Unmet::over(&mut room);
        assert!(say(&mut unmet, said(at(NODE), Priority::Data, 1), b"one"));
        assert!(say(
            &mut unmet,
            said(at(NODE), Priority::DataLow, 9),
            b"two"
        ));
        assert!(say(&mut unmet, said(at(2), Priority::Data, 5), b"of 2"));
        let conduits = [(1, b"one".to_vec()), (9, b"two".to_vec())];
        assert_eq!(kept(&unmet, NODE), conduits, "each by its own numbers");
        assert!(say(&mut unmet, said(at(NODE), Priority::Data, 3), b"three"));
        assert_eq!(kept(&unmet, NODE), [(3, b"three".to_vec())]);
        assert_eq!(kept(&unmet, 2), [(5, b"of 2".to_vec())]);
    }

    /// What was kept until a frame is followed is let go of first: it is followed by no number. Turned
    /// red by a frame judged by a run past its time (`Unmet::follow`).
    #[test]
    fn a_frame_is_not_judged_by_what_is_past_its_time() {
        let mut room = room(ROOM);
        let mut unmet = Unmet::over(&mut room);
        assert!(say(&mut unmet, frame(NODE, 5, UNTIL_MS), b"five"));
        let again = frame(NODE, 5, 2 * UNTIL_MS);
        assert!(!unmet.follow(&again, RING, UNTIL_MS - 1), "CONTROL");
        assert!(unmet.follow(&again, RING, UNTIL_MS));
        assert!(keeps_nothing(&room));
    }
}
