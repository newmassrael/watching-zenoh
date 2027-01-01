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

/// The bytes ahead of the runs: how many bytes the runs take, and where the last of them begins.
const MARKS: usize = 4;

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
        same_node(self.apart(other))
    }

    /// Whether a run whose frame this is goes on with what `other` declares: one of the same conduit and
    /// number, with no entity declared between.
    fn goes_on(&self, other: &Self) -> bool {
        let (Self([_, of @ ..]), Self([_, with @ ..])) = (self, other);
        of == with
    }
}

/// Whether two frames that differ by `apart` ([`UnmetFrame::apart`]) came from one node.
const fn same_node(apart: u64) -> bool {
    apart << 40 == 0
}

/// How many bytes the runs of `room` take, and where the last of them begins.
fn marks(room: &[u8]) -> (usize, usize) {
    let marks = room.first_chunk::<MARKS>().copied().unwrap_or_default();
    let marks = u32::from_le_bytes(marks);
    (usize::from(marks as u16), usize::from((marks >> 16) as u16))
}

/// The bytes of the runs `room` holds.
fn used(room: &[u8]) -> &[u8] {
    let (used, _) = marks(room);
    let runs = room.get(MARKS..).and_then(|runs| runs.get(..used));
    runs.unwrap_or_default()
}

/// A run of declarations one frame, or more one behind the other, carried.
struct Run<'r> {
    frame: UnmetFrame,
    /// The declarations' bytes.
    records: &'r [u8],
    /// Where the run ends, within the runs of its room.
    end: usize,
}

/// The run `at` bytes into those of `room`.
#[inline(never)]
fn run_at(room: &[u8], at: usize) -> Option<Run<'_>> {
    let (head, behind) = used(room).get(at..)?.split_first_chunk::<HEAD>()?;
    let (kept, len) = head.as_chunks::<8>();
    let mut words = [0; WORDS];
    for (word, bytes) in words.iter_mut().zip(kept) {
        *word = u64::from_le_bytes(*bytes);
    }
    let len = usize::from(u16::from_le_bytes(*len.first_chunk()?));
    Some(Run {
        frame: UnmetFrame(words),
        records: behind.get(..len)?,
        // Within the bytes just read.
        end: at.wrapping_add(HEAD).wrapping_add(len),
    })
}

/// Every run `room` holds, in the order they came.
fn runs(room: &[u8]) -> impl Iterator<Item = Run<'_>> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let run = run_at(room, at)?;
        at = run.end;
        Some(run)
    })
}

/// When the first of what `room` keeps is let go of: `None` where it keeps nothing. Each is kept as
/// long as another, so the first that came is the first to go.
pub(crate) fn due_ms(room: &[u8]) -> Option<u64> {
    run_at(room, 0).map(|run| run.frame.until_ms())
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
        let long = room.len() > MARKS + HEAD;
        Unmet::over(room).set_marks(0, 0);
        long
    }

    /// What `room` keeps, begun as [`Self::begin`] does.
    pub(crate) fn over(room: &'a mut [u8]) -> Self {
        Self { room }
    }

    /// Say that the runs take `used` bytes, the last of them beginning `last` bytes into them: both
    /// within a room.
    fn set_marks(&mut self, used: usize, last: usize) {
        if let Some(to) = self.room.first_chunk_mut::<MARKS>() {
            *to = (used as u32 | (last as u32) << 16).to_le_bytes();
        }
    }

    /// What is kept past `now_ms` of the node `node` came from, in the order it came.
    pub(crate) fn of<'s>(
        &'s self,
        node: &'s UnmetFrame,
        now_ms: u64,
    ) -> impl Iterator<Item = (UnmetFrame, &'s [u8])> {
        runs(self.room)
            .filter(move |run| now_ms < run.frame.until_ms() && run.frame.of_node(node))
            .map(|run| (run.frame, run.records))
    }

    /// Let go of what is kept until `now_ms` or sooner, and of all that is kept of the node `gone` came
    /// from, the rest kept in its order.
    pub(crate) fn let_go(&mut self, now_ms: u64, gone: Option<&UnmetFrame>) {
        self.pass(now_ms, gone, true);
    }

    /// Let go of what is kept until `now_ms` or sooner, the rest kept in its order. Of `frame`, where a
    /// number is `missing` ahead of it, all that is kept of its node goes too; with none, the runs of
    /// its conduit run up to its number.
    #[inline(never)]
    fn pass(&mut self, now_ms: u64, frame: Option<&UnmetFrame>, missing: bool) {
        let (mut at, mut gone, mut last) = (0_usize, 0_usize, 0_usize);
        while let Some(Run { frame: of, end, .. }) = run_at(self.room, at) {
            let apart = frame.map_or(u64::MAX, |frame| of.apart(frame));
            let len = end.wrapping_sub(at);
            if now_ms < of.until_ms() && !(missing && same_node(apart)) {
                // What is gone lay ahead of it.
                last = at.wrapping_sub(gone);
                let to = self.room.get_mut(MARKS..);
                if let Some(to) = to.and_then(|runs| runs.get_mut(last..end)) {
                    to.copy_within(to.len().saturating_sub(len).., 0);
                    let number = to.as_chunks_mut::<8>().0.get_mut(1);
                    if let (Some(to), Some(UnmetFrame([_, sn, ..])), 0) = (number, frame, apart) {
                        *to = sn.to_le_bytes();
                    }
                }
            } else {
                gone = gone.wrapping_add(len);
            }
            at = end;
        }
        self.set_marks(at.wrapping_sub(gone), last);
    }

    /// Follow `frame`, read at `now_ms`, on the numbers of `ring`: whether what it declares is to be
    /// kept, as it is not one that came before. What was kept until then is let go of with it, and where
    /// a number is missing ahead of the frame, what was kept of its node.
    pub(crate) fn follow(&mut self, frame: &UnmetFrame, ring: Sn, now_ms: u64) -> bool {
        // One run tells the number of each of its conduit: they are moved on together.
        let before = runs(self.room)
            .map(|run| run.frame)
            .find(|of| now_ms < of.until_ms() && of.of_conduit(frame));
        let missing = before.is_some_and(|of| !sn::consecutive(ring, of.sn(), frame.sn()));
        if missing && before.is_some_and(|of| !sn::precedes(ring, of.sn(), frame.sn())) {
            return false;
        }
        self.pass(now_ms, Some(frame), missing);
        true
    }

    /// Keep `record`, a declaration `frame` carries, behind what is kept: `false` where there is no
    /// room for it.
    #[must_use]
    pub(crate) fn keep(&mut self, frame: &UnmetFrame, record: &[u8]) -> bool {
        let (used, last) = marks(self.room);
        let goes_on = run_at(self.room, last).is_some_and(|run| run.frame.goes_on(frame));
        // The last run ends where the runs do.
        let (head_at, at) = if goes_on {
            (last, used)
        } else {
            (used, used.saturating_add(HEAD))
        };
        let Some(runs) = self.room.get_mut(MARKS..) else {
            return false;
        };
        let to = runs.get_mut(at..).and_then(|to| to.get_mut(..record.len()));
        let Some(to) = to else {
            return false;
        };
        to.copy_from_slice(record);
        // Within the room, as the bytes just written are.
        let end = at.wrapping_add(record.len());
        let head = runs.get_mut(head_at..).and_then(<[u8]>::first_chunk_mut);
        let Some(head): Option<&mut [u8; HEAD]> = head else {
            return false;
        };
        let (words, len) = head.as_chunks_mut::<8>();
        if !goes_on {
            for (to, word) in words.iter_mut().zip(frame.0) {
                *to = word.to_le_bytes();
            }
        }
        if let Some(to) = len.first_chunk_mut() {
            let len = end.wrapping_sub(head_at).wrapping_sub(HEAD);
            *to = (len as u16).to_le_bytes();
        }
        self.set_marks(end, head_at);
        true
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
            .of(&UnmetFrame::node(at(node)), 0)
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
            .of(&UnmetFrame::node(at(NODE)), 0)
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

    /// The last run left goes on with what its frame declares next, moved up as one ahead of it went, or
    /// with the one behind it gone. Turned red by a last run looked for where it lay before
    /// (`Unmet::pass`).
    #[test]
    fn the_last_run_left_goes_on_where_it_lies() {
        let mut room = room(ROOM);
        let mut unmet = Unmet::over(&mut room);
        for node in 1..=3 {
            assert!(say(&mut unmet, frame(node, 1, UNTIL_MS), b"one"));
        }
        unmet.let_go(0, Some(&UnmetFrame::node(at(1))));
        assert!(say(&mut unmet, frame(3, 2, UNTIL_MS), b"two"));
        assert_eq!(kept(&unmet, 3), [(2, b"onetwo".to_vec())], "moved up");
        assert_eq!(kept(&unmet, 2), [(1, b"one".to_vec())]);
        unmet.let_go(0, Some(&UnmetFrame::node(at(3))));
        assert!(say(&mut unmet, frame(2, 2, UNTIL_MS), b"two"));
        assert_eq!(kept(&unmet, 2), [(2, b"onetwo".to_vec())], "the last now");
        unmet.let_go(0, Some(&UnmetFrame::node(at(2))));
        assert!(say(&mut unmet, frame(1, 9, UNTIL_MS), b"nine"));
        assert_eq!(kept(&unmet, 1), [(9, b"nine".to_vec())], "none left before");
    }

    /// Where the bytes run out the next declaration is refused and what is kept stands, and a room
    /// too short for a run is none. Turned red by a write past the room (`Unmet::keep`).
    #[test]
    fn what_finds_no_room_is_refused() {
        const TWO: usize = MARKS + 2 * HEAD + 4;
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
        assert!(!Unmet::begin(&mut [0; MARKS + HEAD]));
        assert!(!Unmet::begin(&mut []));
    }

    /// Every word of a frame is read back as it was kept, whatever family its address is of. Turned red
    /// by a word of a run's head that covers another (`UnmetFrame::new`), or left out of it
    /// (`Unmet::keep`).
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
            let runs: Vec<_> = unmet.of(&node, 0).collect();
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
