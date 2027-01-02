// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The nodes of a group's member table: what every address of one node shares.
//!
//! A row of the table is an address a node sends from. What a node is, whether it is there and what is
//! known of the lines it declared, is of the node and not of any address: its machine lies in one row
//! ([`NodeSeat`]), which each row of its addresses names ([`PeerSlot::home`]). The table reads what the
//! wire says of a node by the numbers of the address it came from ([`crate::member_life`]), gives it to
//! the machine as the event it is, and does at its rows what the machine answers; what it answers for the
//! lines goes to whoever holds them ([`NodeDuties`]). No event is judged here.

use super::*;
use crate::group_member::{
    GroupMemberAddressOverRef, GroupMemberAnswerEndRef, GroupMemberDueEnum as Due,
    GroupMemberEvent, GroupMemberNodeFrameRef, GroupMemberNodeJoinRef, GroupMemberTokensHeardRef,
    GroupMemberWordEndRef, GroupMemberWordTokenRef,
};
use crate::member_duty::{Duty, NodeDuties};
#[cfg(wz_group_counts_loss)]
use crate::member_life::one_count;
use crate::member_life::{judge_frame, judge_join, Held, Judged, MemberLife, Numbers, SaidLife};
use crate::member_node::{MemberNode, NodeEvent, WAIT_MOST_MS};
use core::cell::Cell;

/// The row whose seat a row's node has, and whether the numbers the row holds are of a life of the node
/// before the one it was met in since, at another address.
#[derive(Clone, Copy)]
pub(super) struct Home(u16);

impl Home {
    /// Past every row's number ([`short`]). No bit of a build that counts no loss, which asks it of none.
    const FORMER: u16 = if cfg!(wz_group_counts_loss) {
        1 << 15
    } else {
        0
    };

    pub(super) fn of(row: usize) -> Self {
        Self(short(row) & !Self::FORMER)
    }

    fn row(self) -> usize {
        usize::from(self.0 & !Self::FORMER)
    }

    #[cfg(wz_group_counts_loss)]
    fn is_former(self) -> bool {
        self.0 & Self::FORMER != 0
    }

    #[cfg(wz_group_counts_loss)]
    fn goes_former(&mut self) {
        self.0 |= Self::FORMER;
    }
}

/// Whether a member stands at the address of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ear {
    /// It does, or the row has no address.
    Stands,
    /// It was heard there no more within its lease, or not since the group's link was laid again. The
    /// numbers held of it stay, by which a word of it from there is read.
    Fell,
    /// The same, its last JOIN from there stating terms it can not be read by.
    Unshared,
}

/// The room of a row for one node, which need not be the one whose address the row is.
pub(super) struct NodeSeat {
    /// Whether a node has it ([`Self::TAKEN`]), and what lies in the room of `was` ([`Self::holds`]).
    marks: Cell<u8>,
    /// The low bits of how many nodes the session had come to reach as this one came, or began another life,
    /// last ([`MulticastDispatcher::met_at`]).
    #[cfg(feature = "sample-link-peer")]
    met: Cell<u8>,
    /// The row of the address it was met at last. It stands where any of the node's does.
    last: Cell<u16>,
    /// The numbers held at that address before the JOIN that has yet to be gone on from
    /// ([`Held::was`]). Of no meaning but where they are held ([`Self::was`]), but for the room they
    /// leave meanwhile ([`InWas::Stranger`]).
    was: Cell<Numbers>,
    /// What it ended of the asks the group was made last ([`TurnEnds`]).
    ended: TurnEnds,
    standing: Standing,
    node: MemberNode,
}

/// What lies in the room of a seat for the numbers held before a JOIN ([`NodeSeat::was`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum InWas {
    Nothing,
    Held,
    /// Of no node of the table, whoever has the seat: how many numbers came from an address no node is
    /// known at and were not read, and which address, as the table's links find it. One that gives way to
    /// the numbers goes to another seat, and is lost where each holds numbers or a note.
    #[cfg(wz_group_counts_loss)]
    Stranger,
}

/// What a node ended of its answers to the asks of a group's last turn. It answers in the order it is asked,
/// and the group may lose an ask on a key apart alone: no number of the node's shows that, but the end of an
/// answer to one behind it does. So it holds how many of those asks it ended, from the first on, and whether
/// one is known to have been missed.
///
/// A word of an answer may go unread too, and its end be read: behind a late frame of the life before no
/// word of the life the node is in is read by a number up to that frame's. One that came twice is dropped
/// alike, and is no word missed, so a dropped one counts only where numbers were passed over, till an end is
/// read.
struct TurnEnds(Cell<u16>);

impl TurnEnds {
    /// One of those for its tokens was.
    const TOKENS: u16 = 1 << 15;
    /// One of those for the rest it declares was.
    const REST: u16 = 1 << 14;
    /// Numbers were passed over, and no end was read since.
    const SKIPPED: u16 = 1 << 13;
    /// A word said by one of them went unread in this turn.
    const UNREAD: u16 = 1 << 12;
    /// The count of those ended.
    const ENDED: u16 = Self::UNREAD - 1;

    fn none() -> Self {
        Self(Cell::new(0))
    }

    fn anew(&self) {
        self.0.set(self.0.get() & Self::SKIPPED);
    }

    /// A frame of the node's was read past numbers none was read by.
    fn skips(&self) {
        self.0.set(self.0.get() | Self::SKIPPED);
    }

    /// One went unread, its number behind the last one read.
    fn drops(&self) {
        if self.0.get() & Self::SKIPPED != 0 {
            self.0.set(self.0.get() | Self::UNREAD);
        }
    }

    /// An end is read: what is held of the turn by then.
    fn read(&self) -> u16 {
        let held = self.0.get() & !Self::SKIPPED;
        self.0.set(held);
        held
    }

    /// The `nth` of them, the first of those for the rest where it `begins`. An end that is not the next
    /// one is none that counts; of those for its tokens one missing is nothing to those for the rest.
    fn apart(&self, nth: u16, begins: bool) {
        let held = self.read();
        let (missed, ended) = (held & !Self::ENDED, held & Self::ENDED);
        let missed = if ended == nth {
            missed
        } else if begins && ended < nth {
            missed | Self::TOKENS
        } else {
            return;
        };
        if nth < Self::ENDED {
            self.0.set(missed | nth.saturating_add(1));
        }
    }

    /// The ask for the rest behind those of `apart`: whether each of them was ended too. Where one was not
    /// the node missed it, and no end of the turn is read behind this one: a turn that ended is not made
    /// again.
    fn rest(&self, apart: core::ops::Range<u16>) -> bool {
        let held = self.read();
        let whole = apart.is_empty() || held & Self::ENDED == apart.end;
        if !whole {
            self.0.set(held | Self::REST);
        }
        whole && held & Self::UNREAD == 0
    }

    /// The ask for its tokens on every key, behind the first `apart` of them, or where that is `None` the one
    /// to say them all again, on whatever key: whether that is the end of the turn. A node that names its
    /// keys by a list ends no ask for the rest, which says nothing of one it missed.
    fn tokens(&self, apart: Option<u16>) -> bool {
        let held = self.read();
        let each =
            apart.is_none_or(|apart| held & Self::TOKENS == 0 && held & Self::ENDED >= apart);
        held & (Self::REST | Self::UNREAD) == 0 && each
    }
}

/// The number the node of a seat has while it stands ([`MulticastDispatcher::node_tag`]), 0 of one that
/// stands nowhere, and beside it whether the number one past the row of the seat is some node's.
struct Standing(Cell<u16>);

impl Standing {
    /// Past every row's number ([`short`]).
    const LENT: u16 = 1 << 15;

    fn none() -> Self {
        Self(Cell::new(0))
    }

    fn nth(&self) -> u16 {
        self.0.get() & !Self::LENT
    }

    fn takes(&self, nth: u16) {
        self.0
            .set((self.0.get() & Self::LENT) | (nth & !Self::LENT));
    }

    fn is_lent(&self) -> bool {
        self.0.get() & Self::LENT != 0
    }

    fn lends(&self, lent: bool) {
        self.0.set(self.nth() | if lent { Self::LENT } else { 0 });
    }
}

impl NodeSeat {
    /// A node has it.
    const TAKEN: u8 = 1;
    /// [`InWas::Held`].
    const HELD: u8 = 1 << 1;
    /// [`InWas::Stranger`].
    #[cfg(wz_group_counts_loss)]
    const STRANGER: u8 = 1 << 2;
    /// The marks that say what lies in the room of `was`.
    #[cfg(wz_group_counts_loss)]
    const IN_WAS: u8 = Self::HELD | Self::STRANGER;
    #[cfg(not(wz_group_counts_loss))]
    const IN_WAS: u8 = Self::HELD;

    pub(super) fn free() -> Self {
        Self {
            marks: Cell::new(0),
            #[cfg(feature = "sample-link-peer")]
            met: Cell::new(0),
            last: Cell::new(0),
            was: Cell::new(Numbers {
                heard: 0,
                stated: 0,
            }),
            ended: TurnEnds::none(),
            standing: Standing::none(),
            node: MemberNode::new(),
        }
    }

    fn has(&self, mark: u8) -> bool {
        self.marks.get() & mark != 0
    }

    fn set(&self, mark: u8, so: bool) {
        let others = self.marks.get() & !mark;
        self.marks.set(if so { others | mark } else { others });
    }

    fn taken(&self) -> bool {
        self.has(Self::TAKEN)
    }

    /// What lies in the room of `was`.
    fn holds(&self) -> InWas {
        #[cfg(wz_group_counts_loss)]
        if self.has(Self::STRANGER) {
            return InWas::Stranger;
        }
        if self.has(Self::HELD) {
            InWas::Held
        } else {
            InWas::Nothing
        }
    }

    fn lays(&self, held: InWas) {
        let mark = match held {
            InWas::Nothing => 0,
            InWas::Held => Self::HELD,
            #[cfg(wz_group_counts_loss)]
            InWas::Stranger => Self::STRANGER,
        };
        self.marks.set(self.marks.get() & !Self::IN_WAS | mark);
    }

    /// The numbers held before a JOIN that has yet to be gone on from, `None` where there is no such JOIN.
    fn was(&self) -> Option<Numbers> {
        (self.holds() == InWas::Held).then(|| self.was.get())
    }

    /// The address noted here, and how many numbers came from it ([`InWas::Stranger`]).
    #[cfg(wz_group_counts_loss)]
    fn stranger(&self) -> Option<(u32, u32)> {
        let Numbers { heard, stated } = self.was.get();
        (self.holds() == InWas::Stranger).then(|| (stated, sn::to_wire(heard) as u32))
    }

    #[cfg(wz_group_counts_loss)]
    fn notes(&self, (at, numbers): (u32, u32)) {
        self.lays(InWas::Stranger);
        self.was.set(Numbers {
            heard: sn::from_wire(numbers.into()),
            stated: at,
        });
    }

    /// The lines of the node held in doubt end at `ends_ms`, where a lease of its is known.
    fn leases_former(&self, ends_ms: Option<u64>) {
        if let Some(ends_ms) = ends_ms {
            self.node.former_ends(ends_ms);
        }
    }

    /// Hold `was`, in the place of a stranger's note (`MulticastDispatcher::holds_was`).
    fn hold_was(&self, was: Option<Numbers>) {
        match was {
            Some(was) => {
                self.lays(InWas::Held);
                self.was.set(was);
            }
            #[cfg(wz_group_counts_loss)]
            None if self.holds() == InWas::Stranger => {}
            None => self.lays(InWas::Nothing),
        }
    }
}

/// What the head of a frame came to where its node's machine was asked of it
/// ([`MulticastDispatcher::judge_head`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "what the node's machine answered is told to the session's observer"]
pub struct HeadMet {
    pub judged: HeadIngest,
    /// The member that stands again at the address the frame came from.
    pub arrived: Option<PeerFacts>,
    pub duties: NodeDuties,
}

impl HeadMet {
    const fn of(judged: HeadIngest) -> Self {
        Self {
            judged,
            arrived: None,
            duties: NodeDuties::NONE,
        }
    }
}

/// What a walk of the table's times found ([`MulticastDispatcher::sweep_one`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "what ended is told to the session's observer"]
pub struct Lapsed {
    /// The member whose lease ran out at its address; `None` where a time of a node came.
    pub lost: Option<MulticastPeerLost>,
    pub duties: NodeDuties,
}

impl Lapsed {
    /// No member went, and its node is owed nothing.
    pub(super) const NONE: Self = Self {
        lost: None,
        duties: NodeDuties::NONE,
    };
}

/// The one member a JOIN ends, if any.
#[derive(Clone, Copy)]
pub(super) enum JoinEnds {
    /// The one that stood at its address, of another node, which ended as said; or none.
    Ended(Lapsed),
    /// The member of the JOIN's own node in this row, for the room it is met in.
    Oldest(usize),
}

/// The end of an answer a node said, as `group_member.scxml` reads it (`member_answer_schema.scxml`).
pub type AnswerEnd = GroupMemberAnswerEndRef;

/// How a node said a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenSaid {
    /// In an answer to the last ask this session made, by that ask's id.
    pub ours: bool,
    /// In an answer, to whoever asked.
    pub asked: bool,
}

/// Whether the word of the node of the tag `sender` came from the address it was met at last.
fn is_here(sender: u64) -> bool {
    sender & crate::wire_id::MET_ELSEWHERE_SINCE == 0
}

/// How many nodes a session had come to reach as one of them came, by `low`, the low bits of that count, and
/// `nodes`, those it came to by now: never zero. One that came before the last 256 is taken for one that came
/// later than it did, and none for one that came before: what is asked of a node once each time it came is
/// asked of that one once more at most for each 256 that come, and is never left unasked.
pub const fn count_it_came_by(low: u8, nodes: u32) -> u32 {
    let since = (nodes as u8).wrapping_sub(low);
    let count = nodes.wrapping_sub(since as u32);
    if count == 0 {
        1
    } else {
        count
    }
}

/// A row's number in the 16 bits a row names another by.
fn short(row: usize) -> u16 {
    u16::try_from(row).unwrap_or(u16::MAX)
}

impl<W: MemberRow> PeerSlot<W> {
    /// The numbers held of the node at the row's address: `None` where it admitted none.
    fn numbers(&self) -> Option<Numbers> {
        let heard = self.rx.gates().last_reliable()?;
        let stated = self.rx.noted().stated();
        Some(Numbers { heard, stated })
    }

    /// The row's gates and what its JOIN stated back to `held`.
    fn goes_back_to(&mut self, held: Numbers) {
        self.rx.gates().go_back(held.heard);
        self.rx.noted_mut().stated = held.stated.to_ne_bytes();
    }
}

impl<const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow>
    MulticastDispatcher<MAX_PEERS, Grow, W>
{
    /// The seat `home` where a node has it.
    fn seat(&self, home: usize) -> Option<&NodeSeat> {
        (self.peers.get(home))
            .map(|row| &row.seat)
            .filter(|seat| seat.taken())
    }

    /// The seat of the node whose address row `row` is.
    pub(super) fn seat_of(&self, row: usize) -> Option<&NodeSeat> {
        self.seat(self.home_at(row)?)
    }

    /// Which seat that is.
    pub(super) fn home_at(&self, row: usize) -> Option<usize> {
        let slot = self.peers.get(row).filter(|slot| slot.src.is_some())?;
        Some(slot.home.row())
    }

    /// The seat of the node `zid`; `None` of one no row knows of.
    fn home_of(&self, zid: &SessionZid) -> Option<usize> {
        let mut rows = self.peers.iter();
        let its = |slot: &&PeerSlot<W>| slot.src.is_some() && slot.rx.zid() == Some(zid);
        rows.find(its).map(|slot| slot.home.row())
    }

    /// The rows of the addresses of the node of seat `home`, whether it stands at them or did.
    fn rows_of(&self, home: usize) -> impl Iterator<Item = (usize, &PeerSlot<W>)> + '_ {
        let mut from = 0;
        core::iter::from_fn(move || {
            let at = self.next_of(home, from)?;
            from = at.saturating_add(1);
            Some((at, self.peers.get(at)?))
        })
    }

    /// The first of those rows from row `from` on. Out of line, as each walk of them is its caller's.
    #[inline(never)]
    fn next_of(&self, home: usize, from: usize) -> Option<usize> {
        let its = |slot: &PeerSlot<W>| slot.src.is_some() && slot.home.row() == home;
        let mut rows = from..self.peers.len();
        rows.find(|row| self.peers.get(*row).is_some_and(its))
    }

    /// The node of row `row` was met at that address last. Said of one it stands at alone too.
    pub fn is_met_last(&self, row: usize) -> bool {
        self.seat_of(row)
            .is_some_and(|seat| usize::from(seat.last.get()) == row)
    }

    /// The tag of the node of seat `home` ([`Self::sender_at`]).
    fn tag_of(&self, home: usize) -> u64 {
        if self.config.scope_members {
            // A usize fits 64 bits on every target.
            (home as u64).saturating_add(1)
        } else {
            0
        }
    }

    /// The tag the records of the member in row `row` reach the observer under, by which it keeps what
    /// each node declared apart ([`MulticastConfig::scope_members`]): one for a node at whichever of its
    /// addresses, counted from one. 0 where the group's members are not kept apart.
    pub fn sender_at(&self, row: usize) -> u64 {
        self.home_at(row).map_or(0, |home| self.tag_of(home))
    }

    /// The seat of the node of the tag `sender`.
    fn home_tagged(&self, sender: u64) -> Option<usize> {
        let at = crate::wire_id::sender_tag(sender).checked_sub(1)?;
        let home = usize::try_from(at).ok()?;
        self.seat(home).map(|_| home)
    }

    /// The row of the address the node of the tag `sender` was met at last, which stands where it stands
    /// at any.
    pub fn row_tagged(&self, sender: u64) -> Option<usize> {
        let seat = self.seat(self.home_tagged(sender)?)?;
        Some(usize::from(seat.last.get()))
    }

    /// Whether the node of the tag `sender` is a member now: not from the moment it went, by its Close
    /// or its lease, ahead of the word of each line of its that goes with it.
    pub fn is_member(&self, sender: u64) -> bool {
        let seat = self.home_tagged(sender).and_then(|home| self.seat(home));
        seat.is_some_and(|seat| seat.node.here())
    }

    /// The node of the tag `sender` came, or began another life, as the last of the `nodes` the session came
    /// to reach ([`Self::met_at`]).
    pub fn meets(&self, sender: u64, nodes: u32) {
        #[cfg(feature = "sample-link-peer")]
        if let Some(seat) = self.home_tagged(sender).and_then(|home| self.seat(home)) {
            seat.met.set(nodes as u8);
        }
        #[cfg(not(feature = "sample-link-peer"))]
        let _ = (sender, nodes);
    }

    /// How many nodes the session had come to reach as the node of the tag `sender` came last, of the
    /// `nodes` it came to by now ([`count_it_came_by`]). Noted where a sample says who sent it alone
    /// (`sample-link-peer`).
    pub fn met_at(&self, sender: u64, nodes: u32) -> Option<u32> {
        #[cfg(feature = "sample-link-peer")]
        {
            let seat = self.seat(self.home_tagged(sender)?)?;
            Some(count_it_came_by(seat.met.get(), nodes))
        }
        #[cfg(not(feature = "sample-link-peer"))]
        {
            let _ = (sender, nodes);
            None
        }
    }

    /// When a datagram of the node of the tag `sender` came last, at whichever address: the time of the
    /// words of the one being read.
    // Out of line: each word of a node is timed by it.
    #[inline(never)]
    pub fn heard_ms(&self, sender: u64) -> u64 {
        let rows = (self.home_tagged(sender).into_iter()).flat_map(|home| self.rows_of(home));
        rows.map(|(_, slot)| slot.rx.heard_ms()).max().unwrap_or(0)
    }

    /// How many nodes stand beside this session, each at however many addresses: a node says one end of
    /// an answer, and what the rows count ([`Self::active_peers`]) is of each address.
    pub fn members_met(&self) -> usize {
        let rows = self.peers.iter().enumerate();
        rows.filter(|(at, slot)| slot.stands() && self.is_met_last(*at))
            .count()
    }

    /// A get is asked of the group at `now_ms`, which each node that stands answers, if by its end alone:
    /// whether a JOIN of this session's goes ahead of it, as a node said nothing at any of its addresses
    /// since one was asked. Such a node may have opened again at an address no member is at, with its own
    /// JOIN lost. It reads nothing of a session it heard no JOIN of
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_Z_INFO("Dropping _Z_FRAME from unknown peer");`), and until its next says nothing that would have
    /// it asked who it is ([`Self::note_unmet`]): an interval of this session's is how long each get
    /// would go unheard. What it answers is how a neighbour is known to be reached (RFC 4861, 7.3), and the
    /// lease alone tells one that is gone from it, so the JOINs of one silence go twice as far apart each
    /// time.
    #[inline]
    pub fn asks_members(&self, now_ms: u64) -> bool {
        self.unanswered
            .is_late(now_ms)
            .is_some_and(|asked_ms| self.asks_past(asked_ms, now_ms))
    }

    /// [`Self::asks_members`] of a get late enough behind the one asked at `asked_ms`.
    #[cold]
    #[inline(never)]
    fn asks_past(&self, asked_ms: u32, now_ms: u64) -> bool {
        let heard = |slot: &PeerSlot<W>| {
            let since_ms = slot.rx.heard_at().wrapping_sub(asked_ms);
            since_ms <= u32::MAX >> 1
        };
        // By the node: the address one left stands for its lease.
        let node_heard = |slot: &PeerSlot<W>| {
            let mut rows = self.rows_of(slot.home.row());
            rows.any(|(_, slot)| heard(slot))
        };
        let silent = |slot: &PeerSlot<W>| slot.stands() && !node_heard(slot);
        if self.peers.iter().any(silent) {
            return self.unanswered.joins();
        }
        self.unanswered.asked(now_ms);
        false
    }

    /// Give the node of seat `home` one event.
    // Out of line: the machine turns in one place, whoever hears of the node.
    #[inline(never)]
    fn turn(&self, home: usize, now_ms: u64, event: NodeEvent) -> NodeDuties {
        let Some(seat) = self.seat(home) else {
            return NodeDuties::NONE;
        };
        NodeDuties {
            sender: self.tag_of(home),
            duties: seat.node.give(now_ms, event),
        }
    }

    /// The same of an event that says nothing of the life the node is in.
    fn give(&self, home: usize, now_ms: u64, event: NodeEvent) -> NodeDuties {
        let duties = self.turn(home, now_ms, event);
        self.wakes_for(home, now_ms);
        duties
    }

    /// The table is walked no later than the node of seat `home` has it, or its ask is due.
    #[inline(never)]
    fn wakes_for(&self, home: usize, now_ms: u64) {
        if let Some(next_ms) = self.node_due_ms(home, now_ms) {
            self.lapse_by(next_ms);
        }
    }

    /// When a time of the node of seat `home` comes next. An ask of it that is due by `now_ms` is noted,
    /// which leaves behind the pause of the group's asks ([`Self::takes_ask`]); none ever is of a table
    /// whose host keeps no member's declarations apart ([`MulticastConfig::scope_members`]). A session that
    /// holds no link asks nothing and hears no answer, so the node's silence alone goes on.
    pub(super) fn node_due_ms(&self, home: usize, now_ms: u64) -> Option<u64> {
        let (_, mut times) = self.node_times(home, now_ms)?;
        let due_ms = &mut times[2];
        if self.seat(home)?.node.due().0 == Due::Ask {
            if !self.config.scope_members {
                *due_ms = None;
            } else if due_ms.is_some_and(|due_ms| due_ms <= now_ms) {
                self.wants_ask();
                *due_ms = None;
            }
        }
        times.into_iter().flatten().min()
    }

    /// The times of the node of seat `home`, the one that is given it first where more than one came:
    /// when the lease of a life before is over, when its silence is, and when what it is due next
    /// is ([`MemberNode::due`]). `None` for each that is none; none but the second runs while the
    /// session holds no link.
    #[inline(never)]
    fn node_times(&self, home: usize, now_ms: u64) -> Option<(&NodeSeat, [Option<u64>; 3])> {
        let seat = self.seat(home)?;
        let silent_ms = self.silent_ms(home, seat);
        let times = if self.running {
            let due_ms = seat.node.due_ms(self.lease_of(seat), now_ms);
            [seat.node.former_ms(now_ms), silent_ms, due_ms]
        } else {
            [None, silent_ms, None]
        };
        Some((seat, times))
    }

    /// The lease of the node: the one its last JOIN stated, as far as an hour of its is read.
    fn lease_of(&self, seat: &NodeSeat) -> u64 {
        let slot = self.peers.get(usize::from(seat.last.get()));
        let lease_ms = slot.and_then(|slot| slot.rx.lease_ms());
        lease_ms.unwrap_or_default().min(WAIT_MOST_MS)
    }

    /// Whether the node is to be asked by `now_ms`.
    fn asks_by(&self, seat: &NodeSeat, now_ms: u64) -> bool {
        seat.node.due().0 == Due::Ask
            && (seat.node.due_ms(self.lease_of(seat), now_ms))
                .is_some_and(|due_ms| due_ms <= now_ms)
    }

    /// Whether the group's nodes went with the link the session lost to them (`token-end-on-link-loss`).
    pub(super) fn ends_with_link(&self) -> bool {
        self.config.token_end.get() == crate::policy::TokenEndOnLinkLoss::AtOnce
    }

    /// When the latest lease of the node's addresses is over, of a member that stands at none: the
    /// group's link was lost, and is not known to have taken the node with it. By then already where the
    /// session says that it did ([`Self::ends_with_link`]).
    fn silent_ms(&self, home: usize, seat: &NodeSeat) -> Option<u64> {
        let last = self.peers.get(usize::from(seat.last.get()))?;
        if last.stands() || !seat.node.here() {
            return None;
        }
        if self.ends_with_link() {
            return Some(0);
        }
        let leases = self.rows_of(home).map(|(_, slot)| slot.rx.lapse_due_ms());
        leases.flatten().max()
    }

    /// Give the node of seat `home` the event of a time of its that came by `now_ms`: `None` where none
    /// did.
    pub(super) fn node_time(&self, home: usize, now_ms: u64) -> Option<NodeDuties> {
        let (seat, times) = self.node_times(home, now_ms)?;
        let came = |at_ms: &Option<u64>| at_ms.is_some_and(|at_ms| at_ms <= now_ms);
        let event = match (times.iter().position(came)?, seat.node.due().0) {
            (0, _) => GroupMemberEvent::FormerOver,
            (1, _) => GroupMemberEvent::NodeSilent,
            (_, Due::Window) => GroupMemberEvent::WindowOver,
            (_, Due::Beat) => GroupMemberEvent::BeatOver,
            (_, Due::None | Due::Ask) => return None,
        };
        let duties = self.turn(home, now_ms, NodeEvent::bare(event));
        if event == GroupMemberEvent::FormerOver {
            seat.node.former_ended();
        }
        Some(duties)
    }

    /// A free seat for a node about to be met in row `own`: that row's, or the first of no node. There is
    /// one: each node has one row's, and no address of one lies in `own`.
    fn seats(&mut self, own: usize) -> usize {
        let free = |row: &usize| self.peers.get(*row).is_some_and(|slot| !slot.seat.taken());
        let mut rows = core::iter::once(own).chain(0..self.peers.len());
        let home = rows.find(free).unwrap_or(own);
        if let Some(slot) = self.peers.get_mut(home) {
            let lent = slot.seat.standing.is_lent();
            #[cfg(wz_group_counts_loss)]
            let noted = slot.seat.stranger();
            slot.seat = NodeSeat::free();
            slot.seat.standing.lends(lent);
            #[cfg(wz_group_counts_loss)]
            if let Some(noted) = noted {
                slot.seat.notes(noted);
            }
            slot.seat.set(NodeSeat::TAKEN, true);
            slot.seat.last.set(short(own));
        }
        home
    }

    /// A member stands at one more address, of the node of seat `home`, which has a number from the first on
    /// ([`Self::node_tag`]): the lowest no other that stands has.
    fn counts_in(&mut self, home: usize) {
        self.members = self.members.saturating_add(1);
        if self.seat(home).is_none_or(|seat| seat.standing.nth() != 0) {
            return;
        }
        let free = (self.peers.iter()).position(|slot| !slot.seat.standing.is_lent());
        // Past the numbers there are it has none, as a node past the bits of a get is told apart from none.
        let free = free.filter(|row| *row < usize::from(Standing::LENT - 1));
        if let Some((row, slot)) = free.and_then(|row| Some((row, self.peers.get(row)?))) {
            slot.seat.standing.lends(true);
            if let Some(seat) = self.seat(home) {
                seat.standing.takes(short(row).saturating_add(1));
            }
        }
    }

    /// The node of seat `home`, which stands nowhere any more, has no number: the one it had, or 0.
    fn gives_back(&self, home: usize) -> u16 {
        let Some(seat) = self.seat(home) else {
            return 0;
        };
        let nth = seat.standing.nth();
        let row = usize::from(nth).checked_sub(1);
        if let Some(slot) = row.and_then(|row| self.peers.get(row)) {
            slot.seat.standing.lends(false);
        }
        seat.standing.takes(0);
        nth
    }

    /// The tag of the node that stands at row `row`, which no other that stands has: one for all the
    /// addresses it stands at, for as long as it stands at any, and no more than the nodes that stood with
    /// it, however many are remembered. What a node owes whichever address it speaks from is kept by it
    /// (`crate::get_legs::OwedLegs`), which has few bits. What it declared goes by the tag that outlives its
    /// standing ([`Self::sender_at`]).
    pub fn node_tag(&self, row: usize) -> Option<u64> {
        self.standing_at(row)?;
        self.standing_tag(self.home_at(row)?)
    }

    /// The same of the node whose records are handed under the tag `sender`, where it stands.
    pub fn node_tagged(&self, sender: u64) -> Option<u64> {
        self.standing_tag(self.home_tagged(sender)?)
    }

    fn standing_tag(&self, home: usize) -> Option<u64> {
        let nth = self.seat(home)?.standing.nth();
        (nth != 0).then(|| u64::from(nth))
    }

    /// Nothing is held any more of the node of seat `home`, at any of its addresses.
    // Out of line: a node is forgotten as it leaves and as its last row is taken.
    #[inline(never)]
    fn forget_node(&mut self, home: usize) {
        for row in 0..self.peers.len() {
            if self.home_at(row) == Some(home) {
                self.empties(row);
            }
        }
        if let Some(slot) = self.peers.get(home) {
            slot.seat.set(NodeSeat::TAKEN, false);
        }
    }

    /// Row `row` is of no address any more.
    #[inline(never)]
    fn empties(&mut self, row: usize) {
        let Some(slot) = self.peers.get_mut(row) else {
            return;
        };
        slot.falls(Ear::Stands);
        slot.rx.clear();
        if let Some(src) = slot.src.take() {
            self.by_src.left(&src);
        }
    }

    /// Every node is forgotten, its row's told column kept.
    pub(super) fn forget_nodes(&mut self) {
        for row in 0..self.peers.len() {
            self.empties(row);
            if let Some(slot) = self.peers.get_mut(row) {
                slot.seat.set(NodeSeat::TAKEN, false);
                slot.seat.standing = Standing::none();
                #[cfg(wz_group_counts_loss)]
                slot.seat.lays(InWas::Nothing);
            }
        }
        self.by_src.cleared();
    }

    /// The node of row `row` is met no more at that address: it goes on at the one it was heard at last,
    /// of those it stands at where `standing`. Whether there is one.
    #[inline(never)]
    fn moves_from(&self, row: usize, standing: bool) -> bool {
        let Some(home) = self.home_at(row) else {
            return false;
        };
        let rows = self.rows_of(home);
        let others = rows.filter(|(at, slot)| *at != row && (!standing || slot.stands()));
        let other = others
            .max_by_key(|(_, slot)| slot.rx.lapse_due_ms())
            .map(|(at, _)| at);
        if let (Some(other), Some(seat)) = (other, self.seat(home)) {
            if usize::from(seat.last.get()) == row {
                seat.last.set(short(other));
                seat.hold_was(None);
            }
        }
        other.is_some()
    }

    /// Row `row`, which no member stands in, is taken for an address of the node of seat `home`, or of one
    /// not known yet: what the node it was of has its lines do, where no row knows of that one any more.
    fn takes_row(&mut self, row: usize, home: Option<usize>, now_ms: u64) -> Option<NodeDuties> {
        let of = self.home_at(row);
        let mut duties = None;
        if let Some(of) = of.filter(|of| Some(*of) != home) {
            if !self.moves_from(row, false) {
                let event = GroupMemberEvent::RowTaken;
                duties = Some(self.turn(of, now_ms, NodeEvent::bare(event)));
                self.forget_node(of);
            }
        }
        self.empties(row);
        duties
    }

    /// A row for a new address of the node of seat `home`, or of one not known yet, at `now_ms`: the
    /// first of no address, else of one no member stands at whose node is known by another, else of a node
    /// kept no more (`PeerCommon::is_kept`), else a row added past the last, else the first no member
    /// stands in: a node none of whose addresses is known any more is met as one never met.
    fn free_row(
        &mut self,
        now_ms: u64,
        home: Option<usize>,
        room: impl FnOnce() -> bool,
    ) -> Option<usize> {
        const KEPT: u8 = 3;
        let keeps = |at: usize, slot: &PeerSlot<W>| {
            if slot.src.is_none() {
                0
            } else if home == Some(slot.home.row()) || !self.is_met_last(at) {
                1
            } else if !slot.rx.is_kept(now_ms) {
                2
            } else {
                KEPT
            }
        };
        let rows = self.peers.iter().enumerate();
        let free = rows
            .filter(|(_, slot)| slot.is_free())
            .map(|(at, slot)| (keeps(at, slot), at))
            .min();
        match free {
            Some((keeps, at)) if keeps != KEPT || self.peers.len() >= self.member_cap() => Some(at),
            _ => self.added_row(room).or(free.map(|(_, at)| at)),
        }
    }

    /// What a JOIN from `src` that says `said` of its life and states `sent` next on the ring `ring` says of
    /// the node of seat `home`, `row` being the row of that address where one is.
    fn judges_join(
        &self,
        (home, row): (Option<usize>, Option<usize>),
        said: Option<SaidLife>,
        (sent, ring): (sn::Sn, sn::Sn),
    ) -> Judged {
        let seat = home.and_then(|home| self.seat(home));
        let last = row.is_some_and(|row| self.is_met_last(row));
        let since = seat
            .filter(|_| !last)
            .map(|seat| usize::from(seat.last.get()));
        let held = Held {
            life: seat.map_or_else(Default::default, |seat| seat.node.life.get()),
            last,
            numbers: row
                .filter(|_| seat.is_some())
                .and_then(|row| self.peers.get(row))
                .and_then(PeerSlot::numbers),
            was: seat.and_then(|seat| seat.was()).filter(|_| last),
            since: since
                .and_then(|row| self.peers.get(row))
                .and_then(PeerSlot::numbers),
        };
        judge_join(said, sent, ring, held)
    }

    /// Whether the JOIN `heard` is of the life held of its node, as far as it says.
    #[cfg(wz_group_counts_loss)]
    pub(super) fn goes_on(
        &self,
        row: usize,
        heard: &HeardJoin,
        sent: sn::Sn,
        ring: sn::Sn,
    ) -> bool {
        let goes_on = |life| {
            use MemberLife::{Same, SameMissed, SameSkipped};
            matches!(life, Same | SameMissed | SameSkipped)
        };
        let at = (self.home_at(row), Some(row));
        let Judged { life, was } = self.judges_join(at, heard.life, (sent, ring));
        goes_on(life) || (life != MemberLife::Before && goes_on(was))
    }

    /// Whether the JOIN `heard`, which states `sent` next, goes on in the life its node was met in by the
    /// numbers held at the address of row `row`: that of the JOIN where the node is known `here`, else the
    /// one it was met at last, which is what a new address of a node says its life by.
    #[cfg(wz_group_counts_loss)]
    pub(super) fn is_of_life(
        &self,
        (row, here): (usize, bool),
        heard: &HeardJoin,
        sent: sn::Sn,
        ring: sn::Sn,
    ) -> bool {
        // One further on than a life is known to go passed over what lies between, or is of another.
        let ahead = self
            .standing_at(row)
            .filter(|_| here)
            .is_some_and(|slot| !slot.rx.gates().numbers_anew(sent) && heard.life.is_none());
        ahead || self.goes_on(row, heard, sent, ring)
    }

    /// The row of the address the node `zid` was met at last; `None` of one no row knows of.
    #[cfg(wz_group_counts_loss)]
    pub(super) fn met_last_at(&self, zid: &SessionZid) -> Option<usize> {
        let seat = self.seat(self.home_of(zid)?)?;
        Some(usize::from(seat.last.get()))
    }

    /// How many numbers a JOIN that states these next ones passes over that no address of the node of row
    /// `known` heard, of those that count by one run of numbers in the life it is in: that of the JOIN,
    /// `here`, among them whatever it holds.
    #[cfg(wz_group_counts_loss)]
    pub(super) fn missed_by_all(
        &self,
        known: usize,
        here: Option<usize>,
        (baseline, qos_next_sns): (
            &JoinBaseline,
            Option<&[sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        ),
    ) -> u32 {
        let Some(home) = self.home_at(known) else {
            return 0;
        };
        let sent = next_reliable(baseline, qos_next_sns);
        let ring = sn::mask_from_res(baseline.sn_res);
        let counts = |slot: &PeerSlot<W>| {
            let heard = slot.rx.gates().last_reliable();
            !slot.home.is_former() && heard.is_some_and(|heard| one_count(ring, sent, heard))
        };
        let gates = || {
            (self.rows_of(home))
                .filter(|(at, slot)| here == Some(*at) || counts(slot))
                .map(|(_, slot)| slot.rx.gates())
        };
        let stated = sn::MulticastRxPair {
            reliable: sn::from_wire(baseline.next_sn_reliable),
            best_effort: sn::from_wire(baseline.next_sn_best_effort),
        };
        sn::RxConduitWords::passed_over(gates, ring, stated, qos_next_sns)
    }

    /// Whether the member of row `row` was heard at another address to say some of the numbers a JOIN that
    /// states these next ones passes over there: no frame behind it tells those from the lost.
    #[cfg(wz_group_counts_loss)]
    pub(super) fn heard_beside(
        &self,
        row: usize,
        states: (
            &JoinBaseline,
            Option<&[sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        ),
    ) -> bool {
        let (baseline, qos_next_sns) = states;
        let Some(slot) = self.peers.get(row) else {
            return false;
        };
        let stated = sn::MulticastRxPair {
            reliable: sn::from_wire(baseline.next_sn_reliable),
            best_effort: sn::from_wire(baseline.next_sn_best_effort),
        };
        let ring = sn::mask_from_res(baseline.sn_res);
        let own = || core::iter::once(slot.rx.gates());
        sn::RxConduitWords::passed_over(own, ring, stated, qos_next_sns)
            > self.missed_by_all(row, Some(row), states)
    }

    /// Note that `numbers` came from `at`, what the table's links make of an address no node is known at,
    /// and were not read: beside those noted from there before, else where a seat holds neither numbers
    /// nor a note, else in the place of another note.
    #[cfg(wz_group_counts_loss)]
    pub(super) fn notes_stranger(&self, at: u32, numbers: u32) {
        let seats = || self.peers.iter().map(|slot| &slot.seat);
        let held = self.stranger_numbers(at);
        let found = seats()
            .find(|seat| seat.stranger().is_some_and(|(of, _)| of == at))
            .or_else(|| seats().find(|seat| !seat.taken() && seat.holds() == InWas::Held))
            .or_else(|| seats().find(|seat| seat.holds() == InWas::Nothing))
            .or_else(|| seats().find(|seat| seat.holds() == InWas::Stranger));
        if let Some(seat) = found {
            seat.notes((at, held.saturating_add(numbers)));
        }
    }

    /// How many numbers are noted from `at` ([`Self::notes_stranger`]).
    #[cfg(wz_group_counts_loss)]
    pub(super) fn stranger_numbers(&self, at: u32) -> u32 {
        let mut notes = self.peers.iter().filter_map(|slot| slot.seat.stranger());
        notes.find(|(of, _)| *of == at).map_or(0, |(_, held)| held)
    }

    /// The node of seat `home` began another life with the JOIN row `row` was met by: what its other rows
    /// hold is of one before, until a JOIN is heard there too.
    #[cfg(wz_group_counts_loss)]
    #[cold]
    fn goes_former(&mut self, home: usize, row: usize) {
        for at in 0..self.peers.len() {
            if at != row && self.home_at(at) == Some(home) {
                if let Some(slot) = self.peers.get_mut(at) {
                    slot.home.goes_former();
                }
            }
        }
    }

    /// A node is known at `at` from here on.
    #[cfg(wz_group_counts_loss)]
    fn forgets_stranger(&self, at: u32) {
        for slot in self.peers.iter() {
            if slot.seat.stranger().is_some_and(|(of, _)| of == at) {
                slot.seat.lays(InWas::Nothing);
            }
        }
    }

    /// `seat` holds the numbers `was`; a note of a stranger it held goes to another.
    fn holds_was(&self, seat: &NodeSeat, was: Option<Numbers>) {
        #[cfg(wz_group_counts_loss)]
        let noted = seat.stranger().filter(|_| was.is_some());
        seat.hold_was(was);
        #[cfg(wz_group_counts_loss)]
        if let Some((at, numbers)) = noted {
            self.notes_stranger(at, numbers);
        }
    }

    /// Do at row `row` what `duties` have the numbers held of its node do, `before` being those held there
    /// as the word that has it so came, `last` whether the node was met there last, and `ends_ms` when a
    /// lease of the life before is over. Whether the numbers held are of another life than its next.
    fn renumbers(
        &mut self,
        row: usize,
        duties: NodeDuties,
        (before, last): (Option<Numbers>, bool),
        ends_ms: Option<u64>,
    ) -> bool {
        let Some(home) = self.home_at(row) else {
            return false;
        };
        let mut anew = false;
        for duty in duties.duties {
            let Some(seat) = self.seat(home) else {
                return anew;
            };
            match duty {
                Duty::DoubtLife => {
                    anew = true;
                    self.holds_was(seat, before);
                    seat.leases_former(ends_ms);
                }
                Duty::LeaseLines => seat.leases_former(ends_ms),
                Duty::DoubtLifeAgain => {
                    anew = true;
                    if !last {
                        self.holds_was(seat, before);
                    }
                }
                Duty::EndLife => {
                    anew = true;
                    seat.hold_was(None);
                }
                Duty::KeepFormer => {
                    anew = false;
                    let was = seat.was().filter(|_| last);
                    seat.hold_was(None);
                    if let Some(was) = was {
                        if let Some(slot) = self.peers.get_mut(row) {
                            slot.goes_back_to(was);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(seat) = self.seat(home) {
            if seat.node.held().proved() {
                seat.hold_was(None);
            }
        }
        anew
    }

    /// Meet the JOIN of a member that stands or is to: `found` the row it stands in, `here` the row of the
    /// JOIN's address where its node is known there, and `ends` the member the JOIN ends. What it says of its
    /// node's life is read under either rule; under zenoh's the numbers held of a member stand but where
    /// that life is another, a JOIN of its being no more than a message heard from it.
    pub(super) fn meet_node(
        &mut self,
        join: &HeardJoin,
        (baseline, qos_next_sns): (
            JoinBaseline,
            Option<[sn::MulticastRxPair; crate::qos::Priority::NUM]>,
        ),
        (here, ends): (Option<usize>, JoinEnds),
        room: impl FnOnce() -> bool,
        on_evict: OnEvict<'_, W::Chains>,
    ) -> JoinMet {
        let &HeardJoin {
            zid, src, now_ms, ..
        } = join;
        let (left, leaves) = match ends {
            JoinEnds::Ended(left) => (left, None),
            JoinEnds::Oldest(leaves) => (Lapsed::NONE, Some(leaves)),
        };
        let took_anothers = left.lost.is_some();
        let sent = next_reliable(&baseline, qos_next_sns.as_ref());
        let ring = sn::mask_from_res(baseline.sn_res);
        let found = here.filter(|row| self.standing_at(*row).is_some());
        let known = match here {
            Some(row) => self.home_at(row),
            None => self.home_of(&zid),
        };
        let judged = self.judges_join((known, here), join.life, (sent, ring));
        let mut met = JoinMet {
            left: left.lost,
            gone: left.duties,
            ..JoinMet::of(JoinOutcome::Refreshed)
        };
        if judged.life == MemberLife::Before {
            // Of a life that is over: a word of the member all the same, where one stands there.
            match found.and_then(|row| self.peers.get(row)) {
                Some(slot) => slot.rx.heard(now_ms),
                None => met.outcome = JoinOutcome::Refused(JoinRefuse::Late),
            }
            return met;
        }
        #[cfg(wz_group_counts_loss)]
        let (lives_on, beside) = (
            (here.or_else(|| self.met_last_at(&zid)))
                .is_none_or(|row| self.is_of_life((row, here.is_some()), join, sent, ring)),
            found.is_some_and(|row| self.heard_beside(row, (&baseline, qos_next_sns.as_ref()))),
        );
        #[cfg(not(wz_group_counts_loss))]
        let beside = false;
        let was_last = here.is_some_and(|row| self.is_met_last(row));
        let before = here
            .and_then(|row| self.peers.get(row))
            .and_then(PeerSlot::numbers);
        let seat = known.and_then(|home| self.seat(home));
        let ends_ms = seat.map(|seat| crate::dues::deadline_after(now_ms, self.lease_of(seat)));
        let restates = found
            .and_then(|row| self.peers.get(row))
            .is_some_and(|slot| slot.states_again(sent));
        #[cfg(feature = "group-key-form")]
        let missed = found
            .and_then(|row| self.peers.get(row))
            .is_some_and(|slot| slot.rx.gates().lost_before(sent));
        let row = if let Some(row) = found {
            row
        } else {
            // The row of the address itself, where its last member's leave is told already.
            let own = here.filter(|row| self.peers.get(*row).is_some_and(PeerSlot::is_free));
            let mut row = own.or_else(|| self.free_row(now_ms, known, room));
            // A full table hears a node at the address it is met at: the one it was heard from least
            // lately makes room, once nothing is left to refuse the JOIN for. Its row is room once its
            // leave is told, so without another the node keeps the only address it stands at.
            if let Some(leaves) = leaves {
                let told = self
                    .peers
                    .get(leaves)
                    .is_some_and(|slot| !slot.told.holds());
                row = row.or(told.then_some(leaves));
                if row.is_some() || known.is_some_and(|home| self.stands_beside(home, leaves)) {
                    let gone = self.departs(
                        leaves,
                        MulticastPeerLostReason::Replaced,
                        Departs::Moves,
                        now_ms,
                        on_evict,
                    );
                    (met.left, met.gone) = (gone.lost, gone.duties);
                }
            }
            let Some(row) = row else {
                self.count_refusal();
                met.outcome = JoinOutcome::Refused(JoinRefuse::PeerTableFull);
                return met;
            };
            if own.is_none() {
                if let Some(here) = here {
                    self.empties(here);
                }
                met.taken = self.takes_row(row, known, now_ms).unwrap_or_default();
            }
            met.outcome = JoinOutcome::Admitted;
            row
        };
        let home = known.unwrap_or_else(|| self.seats(row));
        if let Some(slot) = self.peers.get_mut(row) {
            slot.home = Home::of(home);
            if met.outcome == JoinOutcome::Admitted {
                slot.src = Some(src);
                slot.ear = Ear::Stands;
                self.owes_join.met_any();
                self.by_src.admitted(src, row);
                self.peers.relink(|slot| slot.src.map(source_hash));
            }
        }
        if met.outcome == JoinOutcome::Admitted {
            #[cfg(wz_group_counts_loss)]
            self.forgets_stranger(source_hash(src));
            self.counts_in(home);
        }
        #[cfg(wz_group_counts_loss)]
        if !lives_on {
            self.goes_former(home, row);
        }
        if let Some(slot) = self.peers.get_mut(row) {
            slot.rx
                .admit(zid, baseline.whatami, baseline.lease_ms, now_ms);
            #[cfg(feature = "transport-qos")]
            {
                slot.offered_qos = qos_next_sns.is_some();
            }
        }
        let far = self.seat(home).is_some_and(|seat| seat.node.far.get());
        let next = highest_next(&baseline, qos_next_sns.as_ref());
        let Judged { life, was } = judged;
        let said = GroupMemberNodeJoinRef {
            life: life.into(),
            was: was.into(),
            far,
            first: next == 0 || join.begins,
            begins: join.begins,
            stood: self.owes_join.stood(self.config.lease_ms, now_ms),
            awaited: self.owes_join.next.is(NextAsk::HELD),
        };
        met.duties = self.turn(home, now_ms, NodeEvent::join(said));
        if let Some(seat) = self.seat(home) {
            if !was_last {
                seat.hold_was(None);
                seat.last.set(short(row));
            }
            seat.node
                .life
                .set(seat.node.life.get().after(join.life, life));
            if self.stands_beside(home, row) {
                seat.node.far.set(true);
            }
        }
        let doubted = self.renumbers(row, met.duties, (before, was_last), ends_ms);
        // One that states what it did before may have begun again too, neither life having sent anything
        // reliably: the numbers of its best-effort channel are those it states now.
        let begins = match (doubted, restates) {
            (true, _) => sn::JoinBegins::Anew,
            (false, true) => sn::JoinBegins::Perhaps,
            (false, false) => sn::JoinBegins::No,
        };
        // One heard further on at another address seeds them all the same: the next frame here would show
        // what was heard there for lost.
        let stands_on = found.is_some() && ZENOH_JOIN_RULE_BUILT && join.judges_rejoin && !beside;
        if let Some(slot) = self.peers.get_mut(row) {
            if doubted || !stands_on {
                slot.reseed(ring, &baseline, qos_next_sns, begins);
            }
            slot.states(sent, baseline.lease_ms);
        }
        #[cfg(feature = "group-key-form")]
        if let Some(slot) = self.peers.get(row) {
            if missed {
                slot.list().missed();
            }
            if doubted || met.outcome == JoinOutcome::Admitted {
                slot.list().begins(next == 0, qos_next_sns.is_some());
            }
        }
        #[cfg(feature = "group-key-form")]
        if doubted || met.outcome == JoinOutcome::Admitted {
            self.naming.moved();
        }
        if met.outcome == JoinOutcome::Admitted {
            if !self.owes_join.answered_by(next, now_ms) {
                // At an address another node had just before, as one that opens again and again under
                // another id. One known by its id is met at a new address of it as one never met: each of
                // its sockets is another that heard none of the JOINs before.
                self.owes_join.owe(now_ms, took_anothers);
            }
        } else if doubted {
            // One that may have opened its transport anew takes nothing of this session before its JOIN.
            self.owes_join.owe(now_ms, true);
        }
        self.hold_lapse(baseline.lease_ms, now_ms);
        self.wakes_for(home, now_ms);
        met
    }

    /// The member of row `row`, met last there, said the frame of the number ahead of the one its last
    /// JOIN states, which was heard before that JOIN: the two are of one life, as a frame that goes on
    /// from the JOIN is.
    #[cfg(wz_keeps_unmet)]
    pub(crate) fn said_ahead(&mut self, row: usize, now_ms: u64) {
        let Some((home, seat)) = self.home_at(row).and_then(|at| Some((at, self.seat(at)?))) else {
            return;
        };
        let far = seat.node.far.get();
        let said = GroupMemberNodeFrameRef {
            life: MemberLife::Same.into(),
            was: MemberLife::Unknown.into(),
            far,
        };
        let duties = self.turn(home, now_ms, NodeEvent::frame(said));
        debug_assert!(duties.duties.is_none(), "a life that goes on");
        seat.hold_was(None);
    }

    /// Whether the node of seat `home` stands at an address beside that of row `row`.
    #[inline(never)]
    fn stands_beside(&self, home: usize, row: usize) -> bool {
        let mut rows = self.rows_of(home);
        rows.any(|(at, slot)| at != row && slot.stands())
    }

    /// How many addresses the node `zid` stands at.
    pub(super) fn addresses_of(&self, zid: &SessionZid) -> usize {
        self.home_of(zid).map_or(0, |home| {
            self.rows_of(home).filter(|(_, slot)| slot.stands()).count()
        })
    }

    /// The row the node `zid` was heard from least lately of those it stands at: `None` of one that stands
    /// at none.
    pub(super) fn heard_first_at(&self, zid: &SessionZid) -> Option<usize> {
        self.first_heard(self.home_of(zid)?)
    }

    /// The row whose lease is over first of those the node of row `row`, which stands there, stands at.
    pub(super) fn fell_first(&self, row: usize) -> usize {
        let first = self.home_at(row).and_then(|at| self.first_heard(at));
        first.unwrap_or(row)
    }

    /// Of the rows the node of seat `home` stands at the one whose lease is over first.
    fn first_heard(&self, home: usize) -> Option<usize> {
        let rows = self.rows_of(home).filter(|(_, slot)| slot.stands());
        rows.min_by_key(|(_, slot)| slot.rx.lapse_due_ms())
            .map(|(at, _)| at)
    }

    /// Something the node of row `row` said was not heard.
    fn holes(&self, row: usize, now_ms: u64) -> NodeDuties {
        #[cfg(feature = "group-key-form")]
        if let Some(slot) = self.peers.get(row) {
            slot.list().missed();
        }
        self.home_at(row).map_or(NodeDuties::NONE, |home| {
            self.give(home, now_ms, NodeEvent::bare(GroupMemberEvent::NodeHole))
        })
    }

    /// Judge the head of a `Frame` or a `Fragment` from the member at source address `src`, at `now_ms`: its
    /// gates, a link's ([`crate::peer_row::PeerCommon::admit_head`]), and the machine of its node where the
    /// head says something of the life that one is in (§3.1 `Frame -> per-peer RxDispatch`, the §2.3
    /// half-window rule). A frame and a fragment ride one ring of numbers, and an admitted head moves its
    /// channel's baseline to its number. The member is heard before it is judged, as pico marks the peer
    /// received before its SN check: a stale head from a known address is liveness all the same.
    pub fn admit_member_head(
        &mut self,
        src: SocketAddr,
        head: crate::peer_row::RxHead,
        now_ms: u64,
    ) -> HeadMet {
        let row = self.ear_at(src);
        match self.admit_head_of(row, head, now_ms) {
            HeadIngest::Unsettled => self.judge_head(row, head, now_ms),
            judged => HeadMet::of(judged),
        }
    }

    /// The first half of [`Self::admit_member_head`], for a walk that looked the member up already: `row`
    /// the row of the address, `None` for one no node is known at. The next number of a channel nothing
    /// is in doubt of says nothing of its node; any other head is left to [`Self::judge_head`]
    /// ([`HeadIngest::Unsettled`]), which changes the table.
    #[inline]
    pub fn admit_head_of(
        &self,
        row: Option<usize>,
        head: crate::peer_row::RxHead,
        now_ms: u64,
    ) -> HeadIngest {
        if !self.running {
            return HeadIngest::SessionNotRunning;
        }
        let known = row.and_then(|row| Some((row, self.peers.get(row)?, self.seat_of(row)?)));
        let Some((row, slot, seat)) = known else {
            self.note_unmet();
            return HeadIngest::UnknownPeer;
        };
        let (proved, adrift) = {
            let held = seat.node.held();
            (held.proved(), held.adrift())
        };
        let elsewhere = usize::from(seat.last.get()) != row;
        let gates = slot.rx.gates();
        let next = || {
            (proved || head.priority != crate::qos::Priority::DEFAULT)
                && gates.is_next(head.priority, sn::from_wire(head.sn))
        };
        if slot.stands() && !adrift && (!head.reliable || elsewhere || next()) {
            slot.rx.heard(now_ms);
            return slot.gated(row, head);
        }
        HeadIngest::Unsettled
    }

    /// The other half: the head of a frame that says something of its node, of one in doubt, or from an
    /// address its member does not stand at.
    #[cold]
    pub fn judge_head(
        &mut self,
        row: Option<usize>,
        head: crate::peer_row::RxHead,
        now_ms: u64,
    ) -> HeadMet {
        let unknown = |table: &Self| {
            table.note_unmet();
            HeadMet::of(HeadIngest::UnknownPeer)
        };
        let Some(row) = row else {
            return unknown(self);
        };
        let (Some(slot), Some(home)) = (self.peers.get(row), self.home_at(row)) else {
            return unknown(self);
        };
        let (Some(seat), last) = (self.seat(home), self.is_met_last(row)) else {
            return unknown(self);
        };
        let stands = slot.stands();
        let rises = slot.ear == Ear::Fell && last && slot.is_free() && self.has_room();
        if !stands && !rises {
            return unknown(self);
        }
        let stale = HeadIngest::Judged {
            peer_idx: row,
            sn_mask: slot.rx.gates().ring(),
            verdict: sn::RxAdmit::Stale,
        };
        if !(last && head.reliable && head.priority == crate::qos::Priority::DEFAULT) {
            if !stands {
                return unknown(self);
            }
            slot.rx.heard(now_ms);
            if seat.node.held().adrift() {
                return HeadMet::of(stale);
            }
            let mut met = HeadMet::of(slot.gated(row, head));
            if last && head.reliable && met.judged.skips() {
                met.duties = self.holes(row, now_ms);
            }
            return met;
        }
        let before = slot.numbers();
        let held = Held {
            life: seat.node.life.get(),
            last,
            numbers: before,
            was: seat.was(),
            since: None,
        };
        let Judged { life, was } =
            judge_frame(sn::from_wire(head.sn), slot.rx.gates().ring(), held);
        let far = seat.node.far.get();
        let ends_ms = crate::dues::deadline_after(now_ms, self.lease_of(seat));
        let said = GroupMemberNodeFrameRef {
            life: life.into(),
            was: was.into(),
            far,
        };
        let duties = self.turn(home, now_ms, NodeEvent::frame(said));
        self.renumbers(row, duties, (before, last), Some(ends_ms));
        self.wakes_for(home, now_ms);
        let mut met = HeadMet {
            judged: HeadIngest::UnknownPeer,
            arrived: None,
            duties,
        };
        let reads = self
            .seat(home)
            .is_some_and(|seat| seat.node.here() && seat.node.held().reads());
        if !stands && reads {
            met.arrived = self.rises(row, now_ms);
        }
        let Some(slot) = self.standing_at(row) else {
            self.note_unmet();
            return met;
        };
        slot.rx.heard(now_ms);
        met.judged = if reads { slot.gated(row, head) } else { stale };
        #[cfg(feature = "group-key-form")]
        if met.judged.skips() {
            slot.list().missed();
        }
        if let Some(seat) = self.seat(home) {
            match met.judged.verdict() {
                Some(sn::RxAdmit::Gap { .. }) => seat.ended.skips(),
                Some(sn::RxAdmit::Stale) => seat.ended.drops(),
                _ => {}
            }
        }
        met
    }

    /// The member of row `row` stands at its address again, in the life and by the terms it had there.
    fn rises(&mut self, row: usize, now_ms: u64) -> Option<PeerFacts> {
        let slot = self.peers.get_mut(row)?;
        slot.ear = Ear::Stands;
        let facts = slot.as_member();
        let lease_ms = slot.rx.lease_ms().unwrap_or_default();
        let home = slot.home.row();
        self.counts_in(home);
        #[cfg(feature = "group-key-form")]
        self.naming.moved();
        self.hold_lapse(lease_ms, now_ms);
        facts
    }

    /// Let the member in row `row` go for `reason`, its row and what the row keeps of its messages handed
    /// to `on_evict` first: its address falls or is let go of as `how` says, it is counted out, and its
    /// node is given what that is to it. The departure is `None` of an address no member stood at.
    // Out of line: a departure is never a sample's path.
    #[inline(never)]
    pub(super) fn departs(
        &mut self,
        row: usize,
        reason: MulticastPeerLostReason,
        how: Departs,
        now_ms: u64,
        mut on_evict: OnEvict<'_, W::Chains>,
    ) -> Lapsed {
        let none = Lapsed::NONE;
        let Some(home) = self.home_at(row) else {
            return none;
        };
        let sender = self.tag_of(home);
        let Some(slot) = self.peers.get_mut(row) else {
            return none;
        };
        let mut lost = slot.member_zid().map(|peer| MulticastPeerLost {
            peer: *peer,
            reason,
            sender,
            row: short(row),
            node: 0,
        });
        if slot.stands() {
            on_evict.call(row, &mut slot.chains);
            self.members = self.members.saturating_sub(1);
            #[cfg(feature = "group-key-form")]
            self.naming.moved();
        }
        let leaves = how == Departs::Leaves;
        if lost.is_none() && !leaves {
            // Its address fell already, which its node was told.
            return none;
        }
        let unshared = reason == MulticastPeerLostReason::CapabilitiesChanged;
        slot.falls(if unshared { Ear::Unshared } else { Ear::Fell });
        let here = self.is_met_last(row);
        let beside = self.moves_from(row, true);
        if let Some(lost) = (lost.as_mut()).filter(|_| !beside && how != Departs::Moves) {
            lost.node = self.gives_back(home);
        }
        let mut over = false;
        let event = if beside || how == Departs::Moves {
            if let Some(seat) = self.seat(home) {
                let last = usize::from(seat.last.get());
                let many = self.stands_beside(home, last);
                seat.node.far.set(seat.node.far.get() && many);
            }
            // Of an address it stood at no more it was told by then.
            let over = NodeEvent::address_over(GroupMemberAddressOverRef { here });
            lost.is_some().then_some(over)
        } else if !leaves {
            Some(NodeEvent::bare(GroupMemberEvent::NodeSilent))
        } else {
            over = lost.is_some() || !self.moves_from(row, false);
            over.then_some(NodeEvent::bare(GroupMemberEvent::NodeLeft))
        };
        let duties = event.map_or(NodeDuties::NONE, |event| self.turn(home, now_ms, event));
        if over {
            self.forget_node(home);
        } else {
            self.wakes_for(home, now_ms);
        }
        if leaves {
            self.empties(row);
        }
        Lapsed { lost, duties }
    }

    /// The node of the tag `sender` said a token.
    pub fn word_token(&self, sender: u64, said: TokenSaid, now_ms: u64) -> NodeDuties {
        let TokenSaid { ours, asked } = said;
        let here = is_here(sender);
        let said = GroupMemberWordTokenRef { ours, asked, here };
        self.given(sender, now_ms, NodeEvent::word_token(said))
    }

    /// The node of the tag `sender` took back something it declared.
    pub fn word_end(&self, sender: u64, now_ms: u64) -> NodeDuties {
        let here = is_here(sender);
        let said = GroupMemberWordEndRef { here };
        self.given(sender, now_ms, NodeEvent::word_end(said))
    }

    /// The node of the tag `sender` declared something by the number of a key this node did not hear it
    /// say: a declaration lost, as one is that goes with its datagram.
    #[cold]
    pub fn word_unread(&self, sender: u64, now_ms: u64) -> NodeDuties {
        #[cfg(feature = "group-key-form")]
        if let Some(slot) = (self.row_tagged(sender)).and_then(|row| self.peers.get(row)) {
            // Of one whose numbers go unread it says nothing of what was missed.
            if !self.doubts(slot) {
                slot.list().missed();
            }
        }
        self.given(
            sender,
            now_ms,
            NodeEvent::bare(GroupMemberEvent::WordUnread),
        )
    }

    /// Whether the numbers `slot`'s member names keys by go unread for want of what shows whose they are.
    #[cfg(feature = "group-key-form")]
    fn doubts(&self, slot: &PeerSlot<W>) -> bool {
        cfg!(wz_hears_lists) && self.key_list.is_some() && slot.list().is_doubted()
    }

    /// What the node of the tag `sender` said by the number of a key it is not known to have said was
    /// dropped. The log is told, once in the member's life, of one that says no list, as nothing it is sent
    /// tells its deployment why it goes unheard.
    #[cfg(feature = "group-key-form")]
    #[cold]
    pub fn number_unread(&self, sender: u64) {
        let Some(slot) = (self.row_tagged(sender)).and_then(|row| self.peers.get(row)) else {
            return;
        };
        let first = slot.list().drops_number();
        if let Some(src) = slot.src.filter(|_| first) {
            crate::diag_warn!(
                "group member {src}: node {} sends by a number it names a key by in this node's list \
                 or in its own, and nothing it said shows which: what it sends so is dropped and \
                 counted until it answers with the keys it numbers. A node that holds this node's list \
                 is read all along where zext/key-ids/holders states it (told once)",
                crate::diag::PeerId(slot.rx.zid().map(SessionZid::as_slice))
            );
        }
    }

    /// Whether the next ask of the group is for the keys its members number too: nothing shows of one of
    /// them whose its numbers are.
    pub fn asks_keys(&self) -> bool {
        #[cfg(feature = "group-key-form")]
        let asks = (self.peers.iter()).any(|slot| slot.stands() && self.doubts(slot));
        #[cfg(not(feature = "group-key-form"))]
        let asks = false;
        asks
    }

    /// Whether that ask is to have the one for tokens with it, which every node ends an answer to
    /// (`crate::group_ask::KeyedAsk`), though no subscriber hears them: something one of them said so was
    /// dropped since it was asked, or since something of it was missed. Not of one met late that was asked
    /// nothing yet: two nodes of zenoh-pico that answer with a token by one id have a third open its
    /// transport anew.
    pub fn asks_keys_of_all(&self) -> bool {
        #[cfg(feature = "group-key-form")]
        let asks = (self.peers.iter())
            .any(|slot| slot.stands() && self.doubts(slot) && slot.list().is_mute());
        #[cfg(not(feature = "group-key-form"))]
        let asks = false;
        asks
    }

    /// The group was asked for the keys its members number. Said as the ask is sure to leave, and before a
    /// word of its answers is read.
    pub fn keys_asked(&self) {
        #[cfg(feature = "group-key-form")]
        for slot in self.peers.iter() {
            slot.list().asked();
        }
    }

    /// The node of the tag `sender` ended an answer to the last ask that was for them, and so said each it
    /// numbers, at whichever of its addresses.
    #[cfg(feature = "group-key-form")]
    pub fn keys_told(&self, sender: u64) {
        if let Some(home) = self.home_tagged(sender) {
            self.rows_of(home)
                .for_each(|(_, slot)| slot.list().heard_whole());
        }
    }

    /// The group was asked for what its members declared, and no node ended an answer to that ask yet.
    pub fn asked_apart(&self) {
        self.peers.iter().for_each(|slot| slot.seat.ended.anew());
    }

    /// The node of the tag `sender` ended its answer to the `nth` of the asks made last on a key apart, one
    /// with a chunk that begins with `@`, which the group may lose alone. Those for the rest it declares come
    /// behind those for its tokens, and `begins` says that this is their first.
    pub fn apart_ended(&self, sender: u64, nth: u16, begins: bool) {
        if let Some(seat) = self.seat_tagged(sender) {
            seat.ended.apart(nth, begins);
        }
    }

    /// The node of the tag `sender` ended its answer to the ask for the rest it declares, behind those of
    /// `apart`: whether that is the end of all of them ([`TurnEnds::rest`]).
    pub fn rest_ended(&self, sender: u64, apart: core::ops::Range<u16>) -> bool {
        let seat = self.seat_tagged(sender);
        seat.is_some_and(|seat| seat.ended.rest(apart))
    }

    /// Whether the end of its answer to an ask for its tokens is that of the turn: of the one on every key,
    /// behind the first `apart` of those, or of the one to say them again, where that is `None`
    /// ([`TurnEnds::tokens`]).
    pub fn tokens_ended(&self, sender: u64, apart: Option<u16>) -> bool {
        let seat = self.seat_tagged(sender);
        seat.is_some_and(|seat| seat.ended.tokens(apart))
    }

    /// The seat of the node of the tag `sender`.
    fn seat_tagged(&self, sender: u64) -> Option<&NodeSeat> {
        self.home_tagged(sender).and_then(|home| self.seat(home))
    }

    /// The node of the tag `sender` ended an answer.
    pub fn answer_end(&self, sender: u64, end: AnswerEnd, now_ms: u64) -> NodeDuties {
        self.given(sender, now_ms, NodeEvent::answer_end(end))
    }

    #[inline(never)]
    fn given(&self, sender: u64, now_ms: u64, event: NodeEvent) -> NodeDuties {
        self.home_tagged(sender)
            .map_or(NodeDuties::NONE, |home| self.give(home, now_ms, event))
    }

    /// The node of the tag `sender` said something of what it declares that is no answer: it counts among
    /// the changes its JOINs state (`crate::multicast_join::JoinLife`).
    pub fn change_heard(&self, sender: u64) {
        let seat = self.home_tagged(sender).and_then(|home| self.seat(home));
        if let Some(seat) = seat {
            seat.node.life.set(seat.node.life.get().changed());
        }
    }

    /// The life held of the node of the tag `sender`, with what was counted of it.
    #[cfg(wz_keeps_unmet)]
    pub(crate) fn life_of(&self, sender: u64) -> Option<crate::member_life::HeldLife> {
        let seat = self.home_tagged(sender).and_then(|home| self.seat(home))?;
        Some(seat.node.life.get())
    }

    /// Hold that of it again: what was read since is of the count its last JOIN stated.
    #[cfg(wz_keeps_unmet)]
    pub(crate) fn holds_life(&self, sender: u64, life: crate::member_life::HeldLife) {
        if let Some(seat) = self.home_tagged(sender).and_then(|home| self.seat(home)) {
            seat.node.life.set(life);
        }
    }

    /// The node of the tag `sender` asked its group by a number of its own, which it declares and takes
    /// back around the ask in one frame (`crate::interest_build::asks_by_own_number`): its JOINs count
    /// neither, so neither is counted here.
    pub fn ask_heard(&self, sender: u64) {
        let seat = self.home_tagged(sender).and_then(|home| self.seat(home));
        if let Some(seat) = seat {
            seat.node.life.set(seat.node.life.get().asked());
        }
    }

    /// The session heeds the tokens of its group from now on, or those of more keys, `stand` where it
    /// asked the group for those that stand there: what that has it do of the first node past seat `from`,
    /// and the seat to go on from. `None` past the last.
    pub fn tokens_heard(
        &self,
        from: usize,
        stand: bool,
        now_ms: u64,
    ) -> Option<(usize, NodeDuties)> {
        if stand {
            self.owes_join.next.has(NextAsk::HELD, true);
        }
        let event = NodeEvent::tokens_heard(GroupMemberTokensHeardRef { stand });
        self.gives_next((from, false), now_ms, event)
    }

    /// The group is asked at `now_ms` for what its members declare: what that is to the first node past
    /// seat `from` that is to be asked by now, and the seat to go on from. `None` past the last. Given as
    /// the ask is sure to leave, and before a word of its answers is read.
    pub fn asks_node(&self, from: usize, now_ms: u64) -> Option<(usize, NodeDuties)> {
        let event = NodeEvent::bare(GroupMemberEvent::AskDue);
        self.gives_next((from, true), now_ms, event)
    }

    /// Give `event` to the node of the first seat from `from` on, of those to be asked by `now_ms` where
    /// `asked`: what it has the session do, and the seat past it.
    fn gives_next(
        &self,
        (from, asked): (usize, bool),
        now_ms: u64,
        event: NodeEvent,
    ) -> Option<(usize, NodeDuties)> {
        let home = self.next_seat(from, asked.then_some(now_ms))?;
        Some((home.saturating_add(1), self.give(home, now_ms, event)))
    }

    /// The first seat a node has from `from` on, of those to be asked by `by_ms` where one is stated.
    #[inline(never)]
    fn next_seat(&self, from: usize, by_ms: Option<u64>) -> Option<usize> {
        let which = |seat: &NodeSeat| by_ms.is_none_or(|by_ms| self.asks_by(seat, by_ms));
        let mut homes = from..self.peers.len();
        homes.find(|home| self.seat(*home).is_some_and(which))
    }

    /// A frame came from an address no member holds: of a node whose JOIN this one lost, which goes on
    /// saying what nobody reads until its next, an interval on. Any Interest has zenoh-pico say its JOIN
    /// first (`vendor/zenoh-pico/src/session/interest.c` @
    /// `// Push a join in case it's a new node`), so the group is asked where no member is met soon
    /// ([`Self::takes_ask`]), behind a JOIN ([`Self::asks_unmet`]). Nothing tells such a node from one the
    /// group refuses or from an address made up, so one ask is for all of them, further from the last at
    /// each ([`JoinDebt::unmet_pause_ms`]), and none where the table has no row for it, or is of a host that
    /// asks nothing ([`MulticastConfig::scope_members`]).
    #[cold]
    fn note_unmet(&self) {
        let noted = JoinDebt::UNMET | JoinDebt::UNMET_ASKS;
        if self.config.scope_members && !self.owes_join.holds(noted) {
            self.owes_join.meets_unmet();
        }
    }

    /// Whether the ask the host is told to make ([`Self::takes_ask`]) is for frames of no member: behind a
    /// JOIN of the session's, which their node may not have heard either, and whether or not a node is to
    /// be asked beside ([`Self::ask_due`]).
    pub fn asks_unmet(&self) -> bool {
        self.owes_join.holds(JoinDebt::UNMET_ASKS)
    }

    /// The host said all it says for such a frame, and asks nothing.
    pub fn unmet_told(&self) {
        self.owes_join.unmet_over();
    }

    /// The member at row `row`, which a frame was heard of just now, asked the group for all its members
    /// declare: a node no member is at says its JOIN to all of them, whichever asks it, so that ask is this
    /// session's too where it is for such a node alone.
    pub fn another_asks(&self, row: usize) {
        let Some(slot) = self
            .standing_at(row)
            .filter(|_| self.owes_join.holds(JoinDebt::UNMET))
        else {
            return;
        };
        let now_ms = slot.rx.heard_ms();
        self.owes_join.unmet_asked(false);
        self.owes_join.next.unset_unwanted();
        if self.ask_due(now_ms).is_none() {
            self.owes_join.next.makes();
            self.ask_ms.store(now_ms, Ordering::Relaxed);
        }
    }

    /// Whether frames of no member have the group asked from `now_ms` on, the last ask having been made at
    /// `last_ms`: where the table has a row for their node, and the pause after that is over but for the
    /// while its JOIN is waited for.
    #[cold]
    fn takes_unmet(&self, now_ms: u64, last_ms: u64) -> bool {
        if self.owes_join.opened_ms == 0 || !self.has_room() {
            self.owes_join.unmet_over();
            return false;
        }
        let from_ms = (self.owes_join).unmet_from_ms(last_ms, self.config.lease_ms);
        now_ms >= from_ms || self.owes_join.next.is(NextAsk::SET)
    }

    /// Whether the group is to be asked at `now_ms` for what its members declare: a node is to be, or one
    /// no member is at ([`Self::asks_unmet`]), the
    /// JOIN owed the members met left, and the pause since the last ask is over ([`NextAsk`]). Said once a
    /// pause until the host asked ([`Self::asks_node`], [`Self::note_asked`]). `own` is the session's id, by
    /// which each member draws a time of its own.
    pub fn takes_ask(&mut self, now_ms: u64, own: &SessionZid) -> bool {
        const EITHER: u8 = NextAsk::WANTED | NextAsk::SET;
        let lease_ms = self.config.lease_ms;
        let beat_ms = lease_ms / BEATS_OF_LEASE;
        let last_ms = self.ask_ms.load(Ordering::Relaxed).min(now_ms);
        let since_ms = now_ms.saturating_sub(last_ms);
        self.owes_join.rests_unmet(since_ms, lease_ms);
        let next = &self.owes_join.next;
        next.rests(since_ms, beat_ms);
        let unmet = self.owes_join.holds(JoinDebt::UNMET) && self.takes_unmet(now_ms, last_ms);
        if !unmet && !next.is(EITHER) {
            return false;
        }
        let wanted = next.is(NextAsk::WANTED) && self.next_seat(0, Some(now_ms)).is_some();
        if !unmet && !wanted {
            next.has(EITHER, false);
            return false;
        }
        // Behind that JOIN, or the member it is of would drop the ask.
        if !self.owes_join.is(JoinDebt::NONE) {
            return false;
        }
        if !next.is(NextAsk::SET) {
            let mut from_ms = last_ms.saturating_add(NextAsk::pause_ms(next.made(), beat_ms));
            if !wanted {
                // A node that heard a JOIN of this session answers by its own within that.
                from_ms = from_ms.max(now_ms.saturating_add(JOIN_APART_MS));
            }
            let most_ms = NextAsk::apart_ms(self.members as usize, beat_ms);
            let drawn = crate::text_hash::hash_apart(now_ms, own.as_slice());
            let apart_ms = drawn % core::num::NonZeroU64::MIN.saturating_add(most_ms);
            let met_ms = self.owes_join.met_by_ms();
            let at_ms = from_ms.max(now_ms).max(met_ms).saturating_add(apart_ms);
            self.ask_ms.store(at_ms, Ordering::Relaxed);
            next.has(NextAsk::SET, true);
        }
        let due = now_ms >= self.ask_ms.load(Ordering::Relaxed);
        if due {
            next.makes();
            self.ask_ms.store(now_ms, Ordering::Relaxed);
            if unmet {
                self.owes_join.unmet_asked(true);
            }
        }
        due
    }

    /// Whether a node is to be asked at `now_ms` for what it declares, those the last ask was given to and
    /// left out, and whether one of them for its tokens too: `None` where none is to be.
    pub fn ask_due(&self, now_ms: u64) -> Option<bool> {
        let mut home = self.next_seat(0, Some(now_ms))?;
        while !self.seat(home)?.node.held().tokens() {
            let Some(next) = self.next_seat(home.saturating_add(1), Some(now_ms)) else {
                return Some(false);
            };
            home = next;
        }
        Some(true)
    }

    /// The group is to be asked, after the pause since the last ask: a node is to be, or the ask that was
    /// due found no room to leave by.
    pub fn wants_ask(&self) {
        self.owes_join.next.wants();
        if self.asks_unmet() {
            self.owes_join.meets_unmet();
        }
    }

    /// The group was asked, each node that was to be having been given so.
    pub fn note_asked(&self, now_ms: u64) {
        self.owes_join.unmet_over();
        let more = self.ask_due(now_ms).is_some();
        self.owes_join.next.has(NextAsk::WANTED, more);
    }

    /// The word of the asks the session makes its group, for that same test.
    #[cfg(feature = "test-doors")]
    pub fn asked_read(&self) -> u8 {
        self.owes_join.next.0.load(Ordering::Relaxed)
    }

    /// What each row of the table holds of its address and its node: what a test over this crate tells
    /// one state of a group from another by.
    #[cfg(feature = "test-doors")]
    pub fn rows_read(&self) -> impl Iterator<Item = RowRead> + '_ {
        self.peers.iter().enumerate().map(|(row, slot)| {
            let gates = slot.rx.gates();
            let admits = |sn: &u64| {
                let sn = sn::from_wire(*sn);
                gates.admits(crate::qos::Priority::DEFAULT, true, sn)
            };
            let node = self.seat_of(row).map(|seat| &seat.node);
            let due = node.map_or((Due::None, 0), MemberNode::due);
            let states = node.into_iter().flat_map(MemberNode::states);
            RowRead {
                src: slot.src,
                zid: slot.rx.zid().copied(),
                home: short(slot.home.row()),
                stands: slot.stands(),
                last: self.is_met_last(row),
                here: node.is_some_and(MemberNode::here),
                due: due.0,
                asks: due.1,
                states: states.fold(0, |held, state| held | 1 << state as u8),
                former: node.is_some_and(MemberNode::doubts_former),
                stated: slot.rx.noted().stated().into(),
                life: node.map_or((0, 0, 0), |node| node.life.get().read()),
                next: (0..=u8::MAX.into()).find(admits).filter(|_| slot.stands()),
            }
        })
    }
}

/// What becomes of the row of a member that departs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Departs {
    /// It keeps the address and the numbers held there: the member may still stand.
    Falls,
    /// The same, of one met elsewhere as it does, for which it makes room.
    Moves,
    /// It holds them no more: the member said that it goes, or another node has the address.
    Leaves,
}

#[cfg(test)]
mod said_life_tests;

#[cfg(test)]
mod tests {
    #[cfg(feature = "alloc")]
    use super::super::tests::running_growing;
    use super::super::tests::{
        frame_head, heard, running_with, sn0, HeldMark, MarkedRow, NO_LINK_DUTY, OPEN_LINK, SRC_A,
        SRC_B, SRC_C, ZID_A, ZID_B, ZID_C,
    };
    use super::*;
    use crate::sn::RxAdmit;
    use std::vec;
    use std::vec::Vec;

    const LEASE_MS: u64 = 8_000;

    /// The end of an answer that says all the node declares.
    const WHOLE: AnswerEnd = AnswerEnd {
        ours: true,
        alone: false,
        rest: false,
        again: true,
        held: false,
    };

    type Table<const N: usize> = MulticastDispatcher<N>;

    fn table<const N: usize>() -> Table<N> {
        running_with::<N>(MulticastConfig::new(LEASE_MS).scoping_members())
    }

    /// The JOIN of `zid` at `src` that states `next` and says `life`, heard at `now_ms`.
    fn joins<const N: usize, W: MemberRow>(
        d: &mut MulticastDispatcher<N, FixedTable, W>,
        (zid, src): (SessionZid, SocketAddr),
        life: Option<(u32, u32)>,
        next: u64,
        now_ms: u64,
    ) -> JoinMet {
        let baseline = JoinBaseline {
            next_sn_reliable: next,
            lease_ms: LEASE_MS,
            ..sn0()
        };
        let join = HeardJoin {
            life: life.map(|(number, changes)| SaidLife { number, changes }),
            ..heard(zid, src, baseline, false, now_ms)
        };
        d.meet_join(join, |_, _| {})
    }

    fn says<const N: usize, W: MemberRow>(
        d: &mut MulticastDispatcher<N, FixedTable, W>,
        src: SocketAddr,
        sn: u64,
        now_ms: u64,
    ) -> HeadMet {
        d.admit_member_head(src, frame_head(true, sn), now_ms)
    }

    fn told(duties: NodeDuties) -> Vec<Duty> {
        duties.duties.collect()
    }

    /// What the walks up to `now_ms` found.
    fn walks<const N: usize, W: MemberRow>(
        d: &mut MulticastDispatcher<N, FixedTable, W>,
        now_ms: u64,
    ) -> Vec<(bool, Vec<Duty>)> {
        let mut found = Vec::new();
        d.sweep_with(
            now_ms,
            |_| {},
            |gone| found.push((gone.lost.is_some(), told(gone.duties))),
        );
        found
    }

    /// A member of `ZID_A` at `SRC_A` that said its frame 0 in the life its JOIN began, by 1,000.
    fn stands<const N: usize>() -> Table<N> {
        let mut d = table::<N>();
        let met = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
        assert_eq!(told(met.duties), [Duty::Came]);
        let first = says(&mut d, SRC_A, 0, 1_000);
        assert_eq!(first.judged.verdict(), Some(RxAdmit::Accept));
        assert!(told(first.duties).is_empty());
        d
    }

    /// The same whose frame 1 was lost.
    fn stands_unheard<const N: usize>() -> Table<N> {
        let mut d = stands::<N>();
        let gap = says(&mut d, SRC_A, 2, 1_000);
        assert_eq!(gap.judged.verdict(), Some(RxAdmit::Gap { missing: 1 }));
        assert_eq!(told(gap.duties), [Duty::LinesUnsure]);
        d
    }

    /// The asks on the keys apart are answered as each was to its end, in the order they were made, by each
    /// node for itself and from the last ask of the group on: an end said twice, or behind one that is
    /// missing, is none of the next. Here two for the tokens go ahead of two for the rest. The rest ends by
    /// its own, whatever is missing of the tokens'. The tokens end by theirs, and not where the node ended
    /// the rest and missed an ask of it, whose turn would be made no more; where it ended nothing of the
    /// rest, as one that names its keys by a list does, they do. Turned red by ends that are counted alone,
    /// by a part that goes on from the one before (`TurnEnds::apart`), by what was missed of the rest left
    /// unread, or read of a node that ends none of it (`TurnEnds::rest`, `TurnEnds::tokens`), or by ends
    /// kept over an ask (`MulticastDispatcher::asked_apart`).
    #[test]
    fn the_asks_of_a_turn_are_answered_as_each_ended() {
        let mut d = table::<2>();
        let _ = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
        let _ = joins(&mut d, (ZID_B, SRC_B), None, 0, 1_000);
        let [a, b] = [d.sender_at(0), d.sender_at(1)];
        // The ends of those apart; whether the rest ended; the tokens on every key, and those said again,
        // where the rest was ended and where it was not.
        for (ends, rest, behind_rest, alone) in [
            (&[][..], false, [false, false], [false, true]),
            (&[0], false, [false, false], [false, true]),
            (&[1], false, [false, false], [false, true]),
            (&[0, 0], false, [false, false], [false, true]),
            (&[0, 1], false, [false, false], [true, true]),
            (&[0, 0, 1], false, [false, false], [true, true]),
            (&[0, 1, 3], false, [false, false], [true, true]),
            (&[0, 1, 2], false, [false, false], [true, true]),
            (&[0, 1, 2, 3], true, [true, true], [true, true]),
            (&[0, 1, 2, 2, 3, 3], true, [true, true], [true, true]),
            (&[2, 3], true, [false, true], [false, true]),
            (&[0, 2, 3], true, [false, true], [false, true]),
            (&[2, 1, 3], true, [false, true], [false, true]),
        ] {
            let tokens = |d: &Table<2>| [Some(2), None].map(|apart| d.tokens_ended(a, apart));
            d.asked_apart();
            ends.iter()
                .for_each(|nth| d.apart_ended(a, *nth, *nth == 2));
            assert_eq!(tokens(&d), alone, "{ends:?}, none of the rest");
            assert_eq!(d.rest_ended(a, 2..4), rest, "{ends:?}");
            assert_eq!(tokens(&d), behind_rest, "{ends:?}");
            assert!(!d.tokens_ended(b, Some(2)), "CONTROL: {ends:?}: another's");
            assert!(d.rest_ended(a, 4..4), "{ends:?}: none was made for it");
        }
        d.asked_apart();
        assert!(!d.tokens_ended(a, Some(2)), "asked anew");
        assert!(d.tokens_ended(a, Some(0)), "none was made");
    }

    /// An answer whose words were dropped but for its end is not taken for the whole of it, whichever its asks
    /// were: of a node behind a late frame of its life before, until an ask it answers by numbers past that
    /// one's. The CONTROLs are a word that came twice where no number was passed over, or an end was read
    /// since, and another node's. Turned red by a word dropped that is not held against the turn
    /// (`TurnEnds::drops`), by one that came twice held against it (`TurnEnds::read`), or by either kept over
    /// the ask behind (`TurnEnds::anew`).
    #[test]
    fn an_answer_heard_in_part_is_no_whole_one() {
        let stale = |met: HeadMet| met.judged.verdict() == Some(RxAdmit::Stale);
        let ends: [fn(&Table<2>, u64) -> bool; 3] = [
            |d, of| d.tokens_ended(of, None),
            |d, of| d.tokens_ended(of, Some(0)),
            |d, of| d.rest_ended(of, 0..0),
        ];
        for (nth, whole) in ends.into_iter().enumerate() {
            let mut d = table::<2>();
            let _ = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
            let _ = joins(&mut d, (ZID_B, SRC_B), None, 0, 1_000);
            let [a, b] = [d.sender_at(0), d.sender_at(1)];
            let _ = says(&mut d, SRC_A, 0, 1_001);
            d.asked_apart();
            assert!(stale(says(&mut d, SRC_A, 0, 1_002)), "CONTROL: twice");
            assert!(whole(&d, a), "{nth}: nothing was passed over");
            let _ = says(&mut d, SRC_A, 4, 1_003);
            for turn in [1, 3] {
                d.asked_apart();
                assert!(stale(says(&mut d, SRC_A, turn, 1_004)), "{turn}");
                assert!(whole(&d, b), "CONTROL: {nth}: another's");
            }
            let _ = says(&mut d, SRC_A, 5, 1_005);
            assert!(!whole(&d, a), "{nth}: heard in part");
            d.asked_apart();
            assert!(stale(says(&mut d, SRC_A, 5, 1_006)), "CONTROL: twice");
            assert!(whole(&d, a), "{nth}: an end was read since");
        }
    }

    /// A node met first is asked for what it declares only where it said something that no row heard: one
    /// that states another number than the first. Of one that may have been there before the session it is
    /// not asked for its tokens, which may have stood too. Turned red by a node of the first number that
    /// is asked, or by one that was there taken for one that joined (`JoinDebt::stood`).
    #[test]
    fn a_node_met_first_is_asked_where_it_spoke_unheard() {
        const OPENED_MS: u64 = 1_000;
        let (stood_ms, late_ms) = (OPENED_MS + LEASE_MS, OPENED_MS + LEASE_MS + 1);
        for (next, now_ms, duties, asked) in [
            (0, stood_ms, vec![], None),
            (0, late_ms, vec![], None),
            (3, stood_ms, vec![], Some(false)),
            (3, late_ms, vec![Duty::LinesUnsure], Some(true)),
        ] {
            let mut d = table::<2>();
            d.note_joined(OPENED_MS, true);
            let met = joins(&mut d, (ZID_A, SRC_A), None, next, now_ms);
            let told = told(met.duties);
            let (came, rest) = told.split_first().expect("a member");
            assert_eq!(*came, Duty::Came);
            assert_eq!(rest, duties, "{next} at {now_ms}");
            assert_eq!(d.ask_due(now_ms), asked, "{next} at {now_ms}");
        }
    }

    /// The end of an answer to an ask for what is not a token.
    const REST: AnswerEnd = AnswerEnd {
        again: false,
        rest: true,
        alone: true,
        ..WHOLE
    };
    /// The end of an answer to a subscriber that asked for the tokens that stand.
    const HELD: AnswerEnd = AnswerEnd {
        ours: false,
        again: false,
        held: true,
        ..WHOLE
    };

    /// A node that was there before the session is asked as it is met, for its tokens too where a
    /// subscriber asked for those that stand before that: no answer that began ahead of its JOIN was
    /// heard whole. Turned red by an end of such an answer read as the node's
    /// (`GroupMemberNodeJoinRef::awaited`).
    #[test]
    fn a_node_that_was_there_is_asked_as_it_is_met() {
        for stand in [false, true] {
            let mut d = table::<2>();
            d.note_joined(1_000, true);
            assert!(d.tokens_heard(0, stand, 1_000).is_none(), "nobody yet");
            let met = joins(&mut d, (ZID_A, SRC_A), None, 3, 1_000);
            assert_eq!(told(met.duties), [Duty::Came]);
            let tag = d.sender_at(0);
            assert!(d.answer_end(tag, HELD, 1_000).duties.is_none());
            assert_eq!(d.ask_due(1_000), Some(stand), "that end says nothing");
            let (_, asks) = d.asks_node(0, 1_000).expect("the node");
            assert_eq!(told(asks), [Duty::SayAsk]);
            let (end, swept) = if stand {
                (WHOLE, Duty::SweepAsked)
            } else {
                (REST, Duty::SweepRest)
            };
            assert_eq!(told(d.answer_end(tag, end, 1_000)), [swept]);
            assert_eq!(d.ask_due(1_000 + LEASE_MS), None, "answered");
        }
    }

    /// A node met owes two ends: of the answer to the session's ask, and of the one to a subscriber that
    /// asked since for the tokens that stand. It is asked again once the time for either is over, and for
    /// its tokens where the second is. Turned red by an end that is read past (`AnswerEnd::held`), or by a
    /// node asked for its tokens for a subscriber that asked for none.
    #[test]
    fn a_node_is_asked_again_for_the_end_that_is_lost() {
        for stand in [false, true] {
            for (rest, held) in [(false, false), (false, true), (true, false), (true, true)] {
                let mut d = table::<2>();
                d.note_joined(1_000, true);
                let _ = joins(&mut d, (ZID_A, SRC_A), None, 3, 1_000);
                let tag = d.sender_at(0);
                let (_, asks) = d.asks_node(0, 1_000).expect("the node");
                assert_eq!(told(asks), [Duty::SayAsk]);
                let (_, heard) = d.tokens_heard(0, stand, 1_000).expect("the node");
                assert!(heard.duties.is_none());
                if held {
                    assert!(d.answer_end(tag, HELD, 1_000).duties.is_none());
                }
                let owed = stand && !held;
                if rest {
                    let waits: &[Duty] = if owed {
                        &[Duty::SweepRest, Duty::AwaitEnd]
                    } else {
                        &[Duty::SweepRest]
                    };
                    assert_eq!(told(d.answer_end(tag, REST, 1_000)), waits);
                }
                let over_ms = 1_000 + LEASE_MS / BEATS_OF_LEASE;
                assert_eq!(d.ask_due(over_ms - 1), None, "it has its time to answer");
                assert!(walks(&mut d, over_ms).iter().all(|(lost, _)| !lost));
                let asked = (owed || !rest).then_some(owed);
                assert_eq!(d.ask_due(over_ms), asked, "{stand} {rest} {held}");
            }
        }
    }

    /// The end of an answer to a subscriber does not say which it is for, so of two that asked, neither
    /// answered yet, the node is asked by the session, whose ask is for the tokens on every key. Turned
    /// red by the end of the first's answer taken for the second's (`AnswerEnd::held`).
    #[test]
    fn a_node_that_owes_two_subscribers_is_asked_for_both() {
        for second in [false, true] {
            let mut d = table::<2>();
            d.note_joined(1_000, true);
            let _ = joins(&mut d, (ZID_A, SRC_A), None, 3, 1_000);
            let tag = d.sender_at(0);
            assert!(d.asks_node(0, 1_000).is_some());
            assert_eq!(told(d.answer_end(tag, REST, 1_000)), [Duty::SweepRest]);
            let (_, first) = d.tokens_heard(0, true, 1_000).expect("the node");
            assert_eq!(told(first), [Duty::AwaitEnd]);
            if second {
                let (_, heard) = d.tokens_heard(0, true, 1_000).expect("the node");
                assert!(heard.duties.is_none());
            }
            let _ = d.answer_end(tag, HELD, 1_000);
            let over_ms = 1_000 + LEASE_MS / BEATS_OF_LEASE;
            let _ = walks(&mut d, over_ms);
            assert_eq!(d.ask_due(over_ms), second.then_some(true));
        }
    }

    /// A token a node that was there before the session says in an answer may have stood before it, and is
    /// told so till a word of the node's may have gone unheard; one it says unasked is news. Turned red by
    /// the one told as the other (`TokenSaid::asked`).
    #[test]
    fn a_token_that_may_have_stood_before_the_session_is_told_so() {
        let said = |asked| TokenSaid { ours: false, asked };
        let mut d = table::<2>();
        d.note_joined(1_000, true);
        let _ = joins(&mut d, (ZID_A, SRC_A), None, 3, 1_000);
        let tag = d.sender_at(0);
        assert_eq!(told(d.word_token(tag, said(true), 1_000)), [Duty::StandOld]);
        assert_eq!(
            told(d.word_token(tag, said(false), 1_000)),
            [Duty::StandLine]
        );
        assert_eq!(told(d.word_unread(tag, 1_000)), [Duty::LinesUnsure]);
        assert_eq!(
            told(d.word_token(tag, said(true), 1_000)),
            [Duty::StandLine]
        );
    }

    /// A word of a node that says the number of its life, from an address it was met elsewhere since, is
    /// read neither as a token nor as the end of one, and the node is to be asked; of one that does not,
    /// the token stands as the life before may have said it, till that address falls silent. A word no row
    /// could read is asked for of either. The CONTROL is the word from where it was met last. Turned red
    /// by such a word read as one of the life held (`is_here`).
    #[test]
    fn a_word_from_an_address_left_is_of_no_life_known() {
        for life in [None, Some((7, 0))] {
            let stands = || {
                let mut d = table::<4>();
                let _ = joins(&mut d, (ZID_A, SRC_A), life, 0, 1_000);
                let _ = joins(&mut d, (ZID_A, SRC_B), life, 0, 1_000);
                (d.sender_at(0), d)
            };
            let said = TokenSaid {
                ours: false,
                asked: false,
            };
            let (tag, d) = stands();
            let control = told(d.word_token(tag, said, 1_000));
            assert_eq!(control, [Duty::StandLine], "CONTROL: {life:?}");
            assert_eq!(told(d.word_end(tag, 1_000)), [Duty::EndLine], "CONTROL");
            let left = tag | crate::wire_id::MET_ELSEWHERE_SINCE;
            let (_, d) = stands();
            let token = told(d.word_token(left, said, 1_000));
            if life.is_some() {
                assert!(token.is_empty());
                assert_eq!(d.ask_due(1_000), Some(true));
            } else {
                assert_eq!(token, [Duty::StandFormer]);
            }
            let (_, d) = stands();
            assert_eq!(told(d.word_end(left, 1_000)), [Duty::LinesUnsure]);
            assert_eq!(d.ask_due(1_000), Some(true));
            let (_, d) = stands();
            assert_eq!(told(d.word_unread(tag, 1_000)), [Duty::LinesUnsure]);
            assert_eq!(d.ask_due(1_000), Some(true));
        }
    }

    /// A token said from an address its node left ends with the lease of the life it may be of, where
    /// nothing says that this one goes on, though that life was the first the node was met in and had said
    /// nothing. Turned red by a doubt of such a life that gives no lease (`known.unproved` of
    /// `group_member.scxml`).
    #[test]
    fn a_token_from_an_address_left_ends_with_a_lease() {
        let mut d = table::<4>();
        let first = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
        assert_eq!(told(first.duties), [Duty::Came]);
        let moved = joins(&mut d, (ZID_A, SRC_B), None, 0, 2_000);
        assert_eq!(told(moved.duties), [Duty::DoubtLifeAgain, Duty::LeaseLines]);
        let left = d.sender_at(0) | crate::wire_id::MET_ELSEWHERE_SINCE;
        let said = TokenSaid {
            ours: false,
            asked: false,
        };
        assert_eq!(told(d.word_token(left, said, 3_000)), [Duty::StandFormer]);
        for src in [SRC_A, SRC_B] {
            assert!(d.refresh_by_src(src, 9_000));
        }
        let ends_ms = crate::dues::deadline_after(2_000, LEASE_MS);
        assert!(walks(&mut d, ends_ms - 1).is_empty());
        let over = walks(&mut d, ends_ms);
        assert_eq!(over, [(false, [Duty::SweepFormer].into())]);
    }

    /// The lines of a life that may be over outlast the walks of a node that stated a lease longer than an
    /// hour of its is read over (`member_node::WAIT_MOST_MS`). The CONTROL is the end that comes all the
    /// same. Turned red by an hour of the lease as it was stated (`lease_of`).
    #[test]
    fn a_life_doubted_of_a_node_with_a_lease_past_all_bounds_ends_no_line_at_once() {
        const FAR_MS: u64 = 1 << 30;
        for lease_ms in [u64::from(u32::MAX), u64::MAX] {
            let mut d = table::<4>();
            let _ = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
            d.peers[0].rx.hold_to(lease_ms);
            let moved = joins(&mut d, (ZID_A, SRC_B), None, 0, 2_000);
            let doubts = [Duty::DoubtLifeAgain, Duty::LeaseLines];
            assert_eq!(told(moved.duties), doubts, "CONTROL");
            d.peers[1].rx.hold_to(lease_ms);
            for now_ms in [2_001, FAR_MS] {
                let over = walks(&mut d, now_ms);
                assert!(over.is_empty(), "{lease_ms}, by {now_ms}: {over:?}");
            }
            let over = walks(&mut d, FAR_MS + 2_001);
            assert_eq!(over, [(false, [Duty::SweepFormer].into())], "CONTROL");
        }
    }

    /// A node back at an address by the number it left it with is in the life it had there only where that
    /// goes on from what it said at the address it was met at since: one behind that began again, and what
    /// was said since ends with a lease. Turned red by a JOIN read by the numbers of its own address alone
    /// (`judge_join`).
    #[test]
    fn a_node_back_behind_what_it_said_elsewhere_began_again() {
        for (stated, back) in [
            (0, vec![Duty::DoubtLife]),
            (1, vec![Duty::KeepFormer, Duty::LinesUnsure]),
        ] {
            let mut d = table::<4>();
            let _ = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
            let _ = joins(&mut d, (ZID_A, SRC_B), None, 0, 2_000);
            let said = says(&mut d, SRC_B, 0, 2_500);
            assert_eq!(said.judged.verdict(), Some(RxAdmit::Accept));
            let met = joins(&mut d, (ZID_A, SRC_A), None, stated, 3_000);
            assert_eq!(told(met.duties), back, "{stated}");
        }
    }

    /// Of a node whose addresses are both silent for a lease as one walk comes by, the one it was heard at
    /// last is where it is met: a frame from there brings it back. Turned red by addresses let go of in the
    /// order of their rows (`MulticastDispatcher::fell_first`).
    #[test]
    fn a_node_silent_at_two_addresses_is_left_at_the_last() {
        let mut d = table::<4>();
        let life = Some((7, 0));
        for (src, now_ms) in [(SRC_A, 1_000), (SRC_B, 2_000), (SRC_A, 3_000)] {
            let _ = joins(&mut d, (ZID_A, src), life, 0, now_ms);
        }
        let gone = walks(&mut d, 3_000 + LEASE_MS + 1);
        assert_eq!(gone.len(), 2);
        assert_eq!(gone[1], (true, [Duty::Went].into()));
        let back = says(&mut d, SRC_A, 0, 12_000);
        assert_eq!(back.judged.verdict(), Some(RxAdmit::Accept));
        assert!(back.arrived.is_some());
    }

    /// A node a word of was lost is asked behind the JOIN it is owed, once, and the ask ends as the node's
    /// answer does. Turned red by an ask ahead of that JOIN (`MulticastDispatcher::takes_ask`), or by one of a
    /// node that has its time to answer yet or answered (`MulticastDispatcher::ask_due`).
    #[test]
    fn a_node_unheard_is_asked_behind_its_join_until_it_answered() {
        let mut d = stands_unheard::<2>();
        let (tag, own) = (d.sender_at(0), ZID_B);
        assert!(!d.takes_ask(1_000, &own), "its JOIN is owed yet");
        assert!(d.take_owed_join());
        d.note_joined(1_000, true);
        assert!(walks(&mut d, 1_000).is_empty());
        let asked_ms = (1_000..1_000 + LEASE_MS).find(|now_ms| d.takes_ask(*now_ms, &own));
        let asked_ms = asked_ms.expect("within a lease");
        let (next, duties) = d.asks_node(0, asked_ms).expect("the node is to be asked");
        assert_eq!(duties.sender, tag);
        assert_eq!(told(duties), [Duty::SayAsk]);
        assert!(d.asks_node(next, asked_ms).is_none(), "the only node");
        d.note_asked(asked_ms);
        assert!(!d.takes_ask(asked_ms, &own), "asked just now");
        let answers_ms = asked_ms + LEASE_MS / BEATS_OF_LEASE;
        assert_eq!(d.first_lapse_ms(), answers_ms, "it has its time to answer");

        let said = TokenSaid {
            ours: true,
            asked: true,
        };
        let token = d.word_token(tag, said, asked_ms);
        assert_eq!(told(token), [Duty::StandLine]);
        let end = d.answer_end(tag, WHOLE, asked_ms);
        assert_eq!(told(end), [Duty::SweepAsked]);
        let mut later = asked_ms..asked_ms + LEASE_MS;
        assert!(!later.any(|now_ms| d.takes_ask(now_ms, &own)), "answered");
    }

    /// The nodes that stood as the session opened answer its JOIN one after another, and one ask is for
    /// them all. One met later is asked at once. Turned red by an ask as the first is met
    /// (`JoinDebt::met_by_ms`).
    #[test]
    fn the_nodes_that_answer_an_opening_are_asked_by_one_ask() {
        let mut d = table::<4>();
        d.note_joined(1_000, true);
        let own = ZID_B;
        let mut asked = Vec::new();
        for now_ms in 1_000..2_000 {
            let met = match now_ms {
                1_001 => Some((ZID_A, SRC_A)),
                1_004 => Some((SessionZid::from_array([7; 16]), SRC_B)),
                1_500 => Some((SessionZid::from_array([8; 16]), SRC_C)),
                _ => None,
            };
            if let Some(node) = met {
                let met = joins(&mut d, node, None, 3, now_ms);
                assert_eq!(told(met.duties), [Duty::Came]);
                let _ = d.take_owed_join();
                d.note_joined(now_ms, true);
            }
            if d.takes_ask(now_ms, &own) {
                let mut from = 0;
                let mut nodes = 0;
                while let Some((next, duties)) = d.asks_node(from, now_ms) {
                    assert_eq!(told(duties), [Duty::SayAsk]);
                    let _ = d.answer_end(duties.sender, REST, now_ms);
                    (from, nodes) = (next, nodes + 1);
                }
                d.note_asked(now_ms);
                asked.push((now_ms, nodes));
            }
        }
        assert!(
            matches!(asked[..], [(first, 2), (later, 1)] if (1_010..1_030).contains(&first) && (1_500..1_530).contains(&later)),
            "{asked:?}"
        );
    }

    /// Frames of no member have the group asked as the time to answer a JOIN is over, and from there on a
    /// part of the lease apart, then a lease, however many the addresses: as soon again where a member was
    /// met meanwhile, or none came for two leases. Another member's ask is counted for this one's, and a
    /// table with no row left asks nothing. What a member declared is asked for when it is wanted,
    /// whatever time was drawn for those. The CONTROLs are that without such a frame nothing is asked, and
    /// that a host that asks nothing is told of none. Turned red by an ask each time a frame came
    /// (`JoinDebt::unmet_pause_ms`), by one that goes unmade as no node is to be asked
    /// (`MulticastDispatcher::takes_ask`), or by a time drawn for them that a wanted ask waits for
    /// (`NextAsk::wants`).
    #[test]
    fn frames_of_no_member_have_the_group_asked_further_apart_each_time() {
        /// When the group is asked from `from_ms` to `until_ms`, a frame coming all the while from one
        /// of `addresses`, or none.
        fn asked(
            d: &mut Table<3>,
            (from_ms, until_ms): (u64, u64),
            addresses: &[SocketAddr],
        ) -> Vec<u64> {
            let mut asked = Vec::new();
            for (nth, now_ms) in (from_ms..until_ms).step_by(10).enumerate() {
                if let Some(at) = nth.checked_rem(addresses.len()) {
                    let judged = says(d, addresses[at], 0, now_ms).judged;
                    assert_eq!(judged, HeadIngest::UnknownPeer);
                }
                if d.takes_ask(now_ms, &ZID_B) {
                    assert!(d.asks_unmet(), "it is yet to be made");
                    assert_eq!(d.ask_due(now_ms), None, "no member owes an answer");
                    d.note_asked(now_ms);
                    assert!(!d.asks_unmet());
                    asked.push(now_ms);
                }
            }
            asked
        }
        let begun = |config| {
            let mut d = running_with::<3>(config);
            let _ = joins(&mut d, (ZID_A, SRC_A), None, 0, 1);
            d.note_joined(1, true);
            d
        };
        let config = || MulticastConfig::new(LEASE_MS);
        let d = || begun(config().scoping_members());
        let all = (100_000, 100_000 + 4 * LEASE_MS);
        assert_eq!(asked(&mut d(), all, &[]), [0; 0], "CONTROL");
        assert_eq!(
            asked(&mut begun(config()), all, &[SRC_C]),
            [0; 0],
            "CONTROL"
        );
        let apart = [100_100, 100_350, 102_350, 110_350, 118_350, 126_350];
        assert_eq!(asked(&mut d(), all, &[SRC_C]), apart);
        assert_eq!(asked(&mut d(), all, &[SRC_C, SRC_B]), apart, "of two");

        // One that is met has the next asked for at once, and so have two leases without one.
        let mut met = d();
        asked(&mut met, (100_000, 103_000), &[SRC_C]);
        let _ = joins(&mut met, (ZID_C, SRC_C), None, 0, 103_000);
        met.note_joined(103_000, true);
        // Another stands, so the ask is drawn a little apart.
        let soon = asked(&mut met, (103_000, 103_200), &[SRC_B]);
        assert!(matches!(soon[..], [103_100..=103_110]), "met: {soon:?}");
        let mut rests = d();
        asked(&mut rests, (100_000, 103_000), &[SRC_C]);
        asked(&mut rests, (103_000, 119_000), &[]);
        let soon = (119_000, 119_200);
        assert_eq!(asked(&mut rests, soon, &[SRC_C]), [119_100], "rested");

        // Another member's ask is this one's.
        let mut others = d();
        assert_eq!(asked(&mut others, (100_000, 100_100), &[SRC_C]), [0; 0]);
        assert!(others.refresh_by_src(SRC_A, 100_095));
        others.another_asks(0);
        let next = (100_100, 102_000);
        assert_eq!(asked(&mut others, next, &[SRC_C]), [100_350], "another's");

        // One the group had no room for is made again.
        let mut refused = d();
        asked(&mut refused, (100_000, 100_100), &[SRC_C]);
        assert!(refused.takes_ask(100_100, &ZID_B) && refused.asks_unmet());
        refused.wants_ask();
        assert!(!refused.asks_unmet());
        let next = (100_110, 102_000);
        assert_eq!(asked(&mut refused, next, &[SRC_C]), [100_350], "no room");

        // What a member declared waits for no time drawn for those.
        let mut wanted = d();
        asked(&mut wanted, (100_000, 102_300), &[SRC_C]);
        let _ = joins(&mut wanted, (ZID_A, SRC_A), None, 4, 102_300);
        assert!(
            wanted.ask_due(102_300).is_some(),
            "CONTROL: it lost what came before"
        );
        assert!(wanted.join_due_ms() <= 102_300, "at once");

        let mut full = running_with::<1>(config().scoping_members());
        let _ = joins(&mut full, (ZID_A, SRC_A), None, 0, 1);
        full.note_joined(1, true);
        let _ = says(&mut full, SRC_C, 0, 100_000);
        for now_ms in (100_000..101_000).step_by(10) {
            assert!(!full.takes_ask(now_ms, &ZID_B), "no row for it");
        }
    }

    /// What is owed of a JOIN is written with what lies beside it in its word left as it was: each that
    /// writes it, over an ask that is yet to be made for a frame of no member. Turned red by any of them that
    /// writes the whole word (`JoinDebt::owes`).
    #[test]
    fn what_is_owed_of_a_join_leaves_the_frames_of_no_member_noted() {
        type Writes = fn(&mut Table<3>);
        let writes: [(&str, Writes); 5] = [
            ("owed", |d| d.owes_join.owe(200_000, false)),
            ("left", |d| d.note_joined(200_000, true)),
            ("taken", |d| {
                d.owes_join.owe(200_000, false);
                assert!(d.take_owed_join());
            }),
            ("owed again", |d| d.owe_join()),
            ("told", |d| {
                d.owes_join.owe(200_000, false);
                assert!(d.tells_owed_join());
            }),
        ];
        for (what, writes) in writes {
            let mut d = stands::<3>();
            d.note_joined(1_000, true);
            let _ = says(&mut d, SRC_C, 0, 200_000);
            let noted = |d: &Table<3>| d.owes_join.owes.load(Ordering::Relaxed) & JoinDebt::UNMETS;
            assert_ne!(noted(&d), 0, "CONTROL: {what}");
            d.owes_join.unmet_asked(true);
            let held = noted(&d);
            writes(&mut d);
            assert_eq!(noted(&d), held, "{what}");
        }
    }

    /// A node that does not answer is asked again a part of its lease later, for which the table is
    /// walked. Turned red by a table that wakes for its members' leases alone
    /// (`MulticastDispatcher::wakes_for`).
    #[test]
    fn a_node_that_does_not_answer_wakes_the_walk_that_has_it_asked_again() {
        let mut d = stands_unheard::<2>();
        d.note_joined(1_000, true);
        let own = ZID_B;
        let asks = |d: &mut Table<2>, from_ms: u64| {
            let mut times = from_ms..from_ms + LEASE_MS;
            let asked_ms = times.find(|now_ms| {
                let _ = d.refresh_by_src(SRC_A, *now_ms);
                let _ = d.sweep(*now_ms);
                d.takes_ask(*now_ms, &own)
            })?;
            assert!(d.asks_node(0, asked_ms).is_some());
            d.note_asked(asked_ms);
            Some(asked_ms)
        };
        let first_ms = asks(&mut d, 1_000).expect("asked");
        assert_eq!(
            d.first_lapse_ms(),
            first_ms + LEASE_MS / BEATS_OF_LEASE,
            "the walk comes as its time to answer is over"
        );
        let again_ms = asks(&mut d, first_ms + 1).expect("asked again");
        assert!(again_ms >= first_ms + LEASE_MS / BEATS_OF_LEASE);
    }

    /// A node whose whole answer was heard is asked no more while its JOINs state what was heard of it, and
    /// again as a number of its is lost, each ask twice as long after the last, up to a beat of the lease.
    /// Turned red by asks at one pause (`NextAsk::pause_ms`), or by a loss that asks nothing
    /// (`MulticastDispatcher::judge_head`).
    #[test]
    fn a_node_that_loses_all_the_while_is_asked_ever_further_apart() {
        let mut d = stands_unheard::<2>();
        d.note_joined(1_000, true);
        let (tag, own) = (d.sender_at(0), ZID_B);
        let answered = |d: &mut Table<2>, from_ms: u64| {
            let mut times = from_ms..from_ms + LEASE_MS;
            let asked_ms = times.find(|now_ms| d.takes_ask(*now_ms, &own));
            let asked_ms = asked_ms.expect("the node is to be asked");
            assert!(d.asks_node(0, asked_ms).is_some());
            d.note_asked(asked_ms);
            assert_eq!(told(d.answer_end(tag, WHOLE, asked_ms)), [Duty::SweepAsked]);
            asked_ms
        };
        let mut last_ms = answered(&mut d, 1_000);
        let met = joins(&mut d, (ZID_A, SRC_A), None, 3, last_ms);
        assert!(told(met.duties).is_empty());
        assert!(!d.takes_ask(last_ms, &own), "CONTROL: nothing was lost");
        let mut apart = Vec::new();
        for nth in 2..=7 {
            let judged = says(&mut d, SRC_A, 2 * nth, last_ms).judged;
            assert_eq!(judged.verdict(), Some(RxAdmit::Gap { missing: 1 }));
            let asked_ms = answered(&mut d, last_ms);
            apart.push(asked_ms - last_ms);
            last_ms = asked_ms;
        }
        assert_eq!(apart, [62, 125, 250, 500, 1_000, 1_000]);
    }

    /// A declaration by the number of a key the node was not heard to say has a node asked that had
    /// answered in full, and no answer that holds one is the end of what it declares. The CONTROLs are
    /// the same answers with none. Turned red by such a declaration read past
    /// (`MulticastDispatcher::word_unread`).
    #[test]
    fn a_node_that_names_an_unknown_number_is_asked_again() {
        let mut d = stands::<2>();
        d.note_joined(1_000, true);
        let (tag, own) = (d.sender_at(0), ZID_B);
        let mut now_ms = 1_000;
        let mut asks = |d: &mut Table<2>| {
            let until_ms = now_ms + LEASE_MS;
            while !d.takes_ask(now_ms, &own) {
                now_ms += 1;
                let _ = d.refresh_by_src(SRC_A, now_ms);
                let _ = d.sweep(now_ms);
                if now_ms > until_ms {
                    return false;
                }
            }
            assert!(d.asks_node(0, now_ms).is_some());
            d.note_asked(now_ms);
            true
        };
        assert!(!asks(&mut d), "CONTROL: a node heard whole is not");
        let _ = d.word_unread(tag, 10_000);
        assert!(asks(&mut d));
        let _ = d.word_unread(tag, 10_000);
        assert!(
            d.answer_end(tag, WHOLE, 10_000).duties.is_none(),
            "no whole answer"
        );
        assert!(asks(&mut d), "asked for the rest");
        let whole = d.answer_end(tag, WHOLE, 11_000);
        assert_eq!(told(whole), [Duty::SweepAsked], "CONTROL: a whole one");
        assert!(!asks(&mut d), "CONTROL: nothing is unread");
        let _ = d.word_unread(tag, 20_000);
        assert!(asks(&mut d));
        assert_eq!(d.word_unread(tag + 1, 20_000), NodeDuties::NONE, "nobody");
    }

    /// A session none of whose subscribers hears tokens asked a node for the rest alone, a number of which it
    /// had missed: the first that hears them has it asked for its tokens too, whether that ask has its time
    /// yet or the next is due, and a late end of the one before is not the end of that. Turned red by a
    /// subscriber that waits for the ask that is due (`group_member.scxml`, `NoWay`).
    #[test]
    fn a_node_asked_for_the_rest_is_asked_for_tokens_as_a_subscriber_comes() {
        let over_ms = 1_000 + LEASE_MS / BEATS_OF_LEASE;
        for late in [false, true] {
            let mut d = stands::<2>();
            let tag = d.sender_at(0);
            let unasked = TokenSaid {
                ours: false,
                asked: false,
            };
            assert_eq!(told(d.word_token(tag, unasked, 1_000)), [Duty::StandLine]);
            let _ = says(&mut d, SRC_A, 2, 1_000);
            let (_, asks) = d.asks_node(0, 1_000).expect("the node");
            assert_eq!(told(asks), [Duty::SayAsk]);
            let heard_ms = if late { over_ms } else { 1_000 };
            let _ = walks(&mut d, heard_ms);
            let _ = d.tokens_heard(0, false, heard_ms);
            let _ = d.answer_end(tag, REST, heard_ms);
            assert_eq!(d.ask_due(over_ms), Some(true), "{late}");
        }
    }

    /// A node that says its life was there before the session, which is to ask it for the rest alone, a
    /// subscriber having asked for its tokens: a number missing behind the end of that answer may have been
    /// a token of it, which no JOIN tells of, so the session asks for its tokens. The CONTROL is the answer
    /// heard whole. Turned red by such a loss read past while an ask is to go (`group_member.scxml`,
    /// `ToAsk`).
    #[test]
    fn a_node_is_asked_for_tokens_where_a_part_of_a_subscribers_answer_was_lost() {
        for lost in [false, true] {
            let mut d = table::<2>();
            d.note_joined(1_000, true);
            let met = joins(&mut d, (ZID_A, SRC_A), Some((7, 1)), 3, 1_000);
            assert_eq!(told(met.duties), [Duty::Came]);
            let tag = d.sender_at(0);
            assert_eq!(d.ask_due(1_000), Some(false), "CONTROL: for the rest");
            let _ = d.tokens_heard(0, true, 1_000);
            let _ = says(&mut d, SRC_A, if lost { 4 } else { 3 }, 1_000);
            let _ = d.answer_end(tag, HELD, 1_000);
            assert_eq!(d.ask_due(1_000), Some(lost));
        }
    }

    /// A node has one tag at whichever of its addresses, is one member, and goes with the last of them it
    /// stands at. A word from an address it was met at another since says so. Turned red by a tag of an
    /// address (`MulticastDispatcher::sender_at`), or a node that goes with the first of them
    /// (`MulticastDispatcher::departs`).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_node_is_one_member_at_each_of_its_addresses() {
        let mut d = stands::<4>();
        let tag = d.sender_at(0);
        let elsewhere = joins(&mut d, (ZID_A, SRC_B), None, 1, 1_000);
        assert_eq!(elsewhere.outcome, JoinOutcome::Admitted);
        assert_eq!(told(elsewhere.duties), [Duty::DoubtLife, Duty::LinesUnsure]);
        assert_eq!((d.active_peers(), d.members_met()), (2, 1));
        assert_eq!((d.sender_at(0), d.sender_at(1)), (tag, tag));
        // What it names by number at one is no name at the other.
        let senders = [0, 1].map(|row| d.member_sender(row, true).expect("kept apart"));
        let ids = senders.map(|sender| crate::wire_id::sender_entity_id(sender, 7));
        assert_eq!(ids[0], crate::wire_id::sender_entity_id(tag, 7));
        assert_ne!(ids[0], ids[1]);
        assert_eq!(d.row_tagged(tag), Some(1), "met there last");
        let since = crate::wire_id::MET_ELSEWHERE_SINCE;
        let from = |row| d.member_sender(row, true).map(|sender| sender & since != 0);
        assert_eq!((from(0), from(1)), (Some(true), Some(false)));

        let one = d.close_by_src(SRC_B, 1_000).expect("it stood there");
        assert_eq!(one.lost.map(|lost| lost.sender), Some(tag));
        assert_eq!(
            told(one.duties),
            [Duty::LinesUnsure],
            "it stands at the other"
        );
        assert_eq!(d.row_tagged(tag), Some(0));
        let last = d.close_by_src(SRC_A, 1_000).expect("it stood there");
        assert_eq!(told(last.duties), [Duty::Went, Duty::DropLines]);
        assert_eq!(d.row_tagged(tag), None, "nothing is held of it");
    }

    /// A node heard no more within its lease is no member, and what is held of it stays: the next word
    /// of its life has it be one again, its lines told, whether a JOIN or a frame; a JOIN whose numbers
    /// went back doubts the life held. Turned red by a lapsed row emptied
    /// (`MulticastDispatcher::sweep_one`), or by a frame that is not read there
    /// (`MulticastDispatcher::judge_head`).
    #[test]
    fn a_node_that_was_silent_for_a_lease_goes_on_as_it_is_heard() {
        const BACK_MS: u64 = 12_000;
        for (next, back) in [
            (Some(1), [Duty::Came, Duty::TellHeld]),
            (Some(0), [Duty::Came, Duty::DoubtLife]),
            (None, [Duty::Came, Duty::TellHeld]),
        ] {
            let mut d = stands::<2>();
            let tag = d.sender_at(0);
            assert_eq!(
                walks(&mut d, 1_000 + LEASE_MS + 1),
                [(true, [Duty::Went].into())]
            );
            assert_eq!((d.active_peers(), d.peer_index_by_src(SRC_A)), (0, None));
            let duties = if let Some(next) = next {
                let met = joins(&mut d, (ZID_A, SRC_A), None, next, BACK_MS);
                assert_eq!(met.outcome, JoinOutcome::Admitted, "{next}");
                met.duties
            } else {
                let met = says(&mut d, SRC_A, 1, BACK_MS);
                assert_eq!(met.judged.verdict(), Some(RxAdmit::Accept));
                let arrived = met.arrived.expect("it stands there again");
                assert_eq!((arrived.zid, arrived.addr), (ZID_A, SRC_A));
                met.duties
            };
            assert_eq!(
                (duties.sender, told(duties)),
                (tag, back.into()),
                "{next:?}"
            );
            assert_eq!((d.active_peers(), d.peer_index_by_src(SRC_A)), (1, Some(0)));
        }
    }

    /// A member whose JOIN states the numbers it began with may have begun again: the lines of the life
    /// held end a lease later where nothing says that it goes on, and a frame of that life says so, whose
    /// numbers are held again. Turned red by an end that is not walked for
    /// (`MulticastDispatcher::node_time`), or by the numbers of that life let go of
    /// (`MulticastDispatcher::renumbers`).
    #[test]
    fn a_life_in_doubt_ends_with_its_lease_or_goes_on_by_its_next_frame() {
        for goes_on in [false, true] {
            let mut d = stands::<2>();
            for sn in 1..4 {
                let judged = says(&mut d, SRC_A, sn, 1_000).judged;
                assert_eq!(judged.verdict(), Some(RxAdmit::Accept), "{sn}");
            }
            let met = joins(&mut d, (ZID_A, SRC_A), None, 0, 2_000);
            assert_eq!(met.outcome, JoinOutcome::Refreshed);
            assert_eq!(told(met.duties), [Duty::DoubtLife]);
            let next = says(&mut d, SRC_A, if goes_on { 4 } else { 0 }, 3_000);
            assert_eq!(next.judged.verdict(), Some(RxAdmit::Accept), "{goes_on}");
            let kept: &[Duty] = if goes_on { &[Duty::KeepFormer] } else { &[] };
            assert_eq!(told(next.duties), kept);
            assert!(d.refresh_by_src(SRC_A, 9_000));
            let ends_ms = crate::dues::deadline_after(2_000, LEASE_MS);
            assert!(walks(&mut d, ends_ms - 1).is_empty(), "{goes_on}");
            let over = walks(&mut d, ends_ms);
            assert_eq!(over, [(false, [Duty::SweepFormer].into())], "{goes_on}");
        }
    }

    /// A node that begins again and states next the very number heard last of the life before is waited for
    /// at that number: its first word is read, and a JOIN that states it again doubts nothing more. The
    /// life before goes on by the number that was its next all the same. Turned red by a row that stays
    /// past the number stated, as of a node that did not begin again (`RxSnWords::seed_pair`).
    #[test]
    fn a_life_that_begins_at_the_number_heard_last_is_heard_from_there() {
        for goes_on in [false, true] {
            let mut d = stands::<2>();
            for sn in 1..4 {
                let judged = says(&mut d, SRC_A, sn, 1_000).judged;
                assert_eq!(judged.verdict(), Some(RxAdmit::Accept), "{sn}");
            }
            let joined = |d: &mut MulticastDispatcher<2>, next, now_ms| {
                told(joins(d, (ZID_A, SRC_A), None, next, now_ms).duties)
            };
            assert_eq!(joined(&mut d, 4, 1_500), [], "CONTROL: it goes on");
            assert_eq!(
                joined(&mut d, 3, 2_000),
                [Duty::DoubtLife, Duty::LinesUnsure]
            );
            assert_eq!(joined(&mut d, 3, 2_500), [], "it says no more than before");
            let next = says(&mut d, SRC_A, if goes_on { 4 } else { 3 }, 3_000);
            assert_eq!(next.judged.verdict(), Some(RxAdmit::Accept), "{goes_on}");
            let kept: &[Duty] = if goes_on { &[Duty::KeepFormer] } else { &[] };
            assert_eq!(told(next.duties), kept);
        }
    }

    /// A JOIN that says the number of its life is read by it: another ends the lines of the one held, and
    /// one of a life that is over changes nothing, and admits nobody where no member stands. Turned red by
    /// a JOIN of an older life taken for the node's (`MulticastDispatcher::meet_node`).
    #[test]
    fn a_life_that_says_its_number_is_over_at_the_next() {
        let mut d = table::<2>();
        let a = (ZID_A, SRC_A);
        let met = joins(&mut d, a, Some((7, 0)), 0, 1_000);
        assert_eq!(told(met.duties), [Duty::Came]);
        let other = joins(&mut d, a, Some((8, 0)), 0, 1_100);
        assert_eq!(told(other.duties), [Duty::EndLife]);
        let late = joins(&mut d, a, Some((7, 0)), 0, 1_200);
        assert_eq!(late, JoinMet::of(JoinOutcome::Refreshed));
        assert_eq!(
            walks(&mut d, 1_201 + LEASE_MS),
            [(true, [Duty::Went].into())]
        );
        let late = joins(&mut d, a, Some((7, 0)), 0, 12_000);
        assert_eq!(late.outcome, JoinOutcome::Refused(JoinRefuse::Late));
        assert_eq!(d.active_peers(), 0);
    }

    /// Of a node whose life was doubted, a session that holds no link times its silence alone: what it was
    /// asked, and the lease of the life before, wait for one. The CONTROL is the session that kept its
    /// link. Turned red by a walk that gives a node another time of its there
    /// (`MulticastDispatcher::node_time`).
    #[test]
    fn a_session_with_no_link_times_the_silence_of_its_nodes_alone() {
        let ends = |holds: bool| {
            let mut d = stands_unheard::<4>();
            let doubted = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
            assert!(told(doubted.duties).contains(&Duty::DoubtLife));
            if !holds {
                assert!(d.notify_link_lost().release());
            }
            walks(&mut d, 1_001 + LEASE_MS)
        };
        assert_eq!(ends(false), [(false, [Duty::Went].into())]);
        assert_ne!(ends(true), ends(false), "CONTROL");
    }

    /// The end of this session's link says nothing of the group's nodes: one heard again goes on with no
    /// word of it, and one that is not is no member once its lease is over, whether the session runs or
    /// not. A session that is stopped holds none. Turned red by a release that tells its nodes' end
    /// (`MulticastDispatcher::session_duties`), or by a walk that asks for a running session
    /// (`MulticastDispatcher::sweep_one`).
    #[test]
    fn a_node_outlives_the_link_of_the_session_by_its_lease() {
        for returns in [false, true] {
            let mut d = stands::<2>();
            assert!(d.notify_link_lost().release());
            assert_eq!(d.active_peers(), 0);
            assert!(walks(&mut d, 2_000).is_empty(), "nothing is told of it");
            if returns {
                d.renew(MulticastConfig::new(LEASE_MS).scoping_members());
                assert_eq!(d.create(), OPEN_LINK);
                assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
                let met = joins(&mut d, (ZID_A, SRC_A), None, 1, 3_000);
                assert_eq!(met.outcome, JoinOutcome::Admitted);
                assert!(told(met.duties).is_empty(), "it never went");
            }
            let left = [(returns, [Duty::Went].into())];
            assert_eq!(walks(&mut d, 3_001 + LEASE_MS), left, "{returns}");
        }
        let mut d = stands::<2>();
        assert!(d.stop().release());
        assert_eq!(d.sender_at(0), 0, "nobody");
        assert!(walks(&mut d, 60_000).is_empty());
    }

    /// Under `token-end-on-link-loss` = `at-once` each node went with the link the session lost to it, which
    /// the next walk tells once whether the session runs again by then or not; the walk is due as the link
    /// ends, and a node heard after it is one that came back. One that was let go of before is told of no
    /// more. The CONTROL is the session that kept its link. Turned red by a walk that waits for the lease
    /// there (`MulticastDispatcher::silent_ms`), or by one that is not due (`MulticastDispatcher::session_duties`).
    #[test]
    fn a_node_goes_with_the_link_of_a_session_that_says_so() {
        use crate::policy::TokenEndOnLinkLoss;
        let config = MulticastConfig {
            token_end: crate::policy_binding::Bound::select(TokenEndOnLinkLoss::AtOnce)
                .expect("a build that holds a table admits it"),
            ..MulticastConfig::new(LEASE_MS).scoping_members()
        };
        for returns in [false, true] {
            let mut d = Table::<2>::new(config);
            assert_eq!(d.create(), OPEN_LINK);
            assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
            let met = joins(&mut d, (ZID_A, SRC_A), None, 0, 1_000);
            assert_eq!(told(met.duties), [Duty::Came]);
            assert!(walks(&mut d, 1_500).is_empty(), "CONTROL: its link stands");
            assert!(d.first_lapse_ms() > 1_500, "CONTROL");
            assert!(d.notify_link_lost().release());
            assert!(d.first_lapse_ms() <= 1_500, "{returns}: due at once");
            if returns {
                d.renew(config);
                assert_eq!(d.create(), OPEN_LINK);
                assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
            }
            let went = [(false, [Duty::Went].into())];
            assert_eq!(walks(&mut d, 1_500), went, "{returns}");
            assert!(walks(&mut d, 60_000).is_empty(), "{returns}: once");
        }
    }

    /// A full table hears a node at the address it is met at: the one it had makes room, which is no
    /// going of the node. Turned red by a JOIN refused there (`MulticastDispatcher::heard_first_at`), or
    /// by a node that goes with its last row (`Departs::Moves`).
    #[test]
    fn a_full_table_moves_a_node_to_its_new_address() {
        let mut d = stands::<1>();
        let tag = d.sender_at(0);
        let met = joins(&mut d, (ZID_A, SRC_B), None, 1, 2_000);
        assert_eq!(met.outcome, JoinOutcome::Admitted);
        let left = met.left.map(|lost| (lost.reason, lost.sender));
        assert_eq!(left, Some((MulticastPeerLostReason::Replaced, tag)));
        assert_eq!(
            told(met.gone),
            [Duty::LinesUnsure],
            "what was said there alone"
        );
        assert!(told(met.taken).is_empty());
        assert_eq!(told(met.duties), [Duty::DoubtLife, Duty::LinesUnsure]);
        assert_eq!((d.active_peers(), d.sender_at(0)), (1, tag));
        let other = joins(&mut d, (ZID_B, SRC_A), None, 0, 2_000);
        let full = JoinOutcome::Refused(JoinRefuse::PeerTableFull);
        assert_eq!(other.outcome, full, "CONTROL: another node");
    }

    /// A node that opens its transport anew again and again within a lease, at a port of its own each time,
    /// holds so many rows of its group and no more: the address it was heard at least lately goes, one it
    /// speaks at all along stands, and a node met past them is tagged as the second that stands. Turned red
    /// by each address held to its lease's end (`MulticastDispatcher::meet_join_seated`), or by a node
    /// tagged by the row of its address (`MulticastDispatcher::node_tag`).
    #[test]
    fn a_node_that_opens_anew_again_and_again_holds_a_few_rows() {
        const ROWS: usize = 4 * ADDRESSES_OF_A_NODE;
        let mut d = stands::<ROWS>();
        let at = |nth: usize| SocketAddr::new(SRC_A.ip(), 40_100 + nth as u16);
        for nth in 0..ROWS {
            let now_ms = 1_001 + nth as u64;
            let speaks = joins(&mut d, (ZID_A, SRC_A), None, 1, now_ms);
            assert_eq!(speaks.outcome, JoinOutcome::Refreshed, "{nth}");
            let met = joins(&mut d, (ZID_A, at(nth)), None, 1, now_ms);
            assert_eq!(met.outcome, JoinOutcome::Admitted, "{nth}");
            let held = (nth + 2).min(ADDRESSES_OF_A_NODE);
            assert_eq!((d.active_peers(), d.members_met()), (held, 1), "{nth}");
            let left = met.left.map(|lost| lost.reason);
            let gone = nth + 2 > ADDRESSES_OF_A_NODE;
            let moved = gone.then_some(MulticastPeerLostReason::Replaced);
            assert_eq!(left, moved, "{nth}");
        }
        let last = ROWS + 1 - ADDRESSES_OF_A_NODE;
        assert!((0..ROWS).all(|nth| d.row_of(at(nth)).is_some() == (nth >= last)));
        let met = joins(&mut d, (ZID_B, SRC_B), None, 0, 1_100);
        assert_eq!(met.outcome, JoinOutcome::Admitted);
        let tags =
            [SRC_A, at(last), SRC_B].map(|src| d.row_of(src).and_then(|row| d.node_tag(row)));
        assert_eq!(tags, [1, 1, 2].map(Some));
    }

    /// [`a_node_that_opens_anew_again_and_again_holds_a_few_rows`] of more openings than the table has rows,
    /// in one that grows and in one that does not: each is met, by a row of an address the node left, and
    /// another node is met past them. Turned red by a row such a node can not take again
    /// (`MulticastDispatcher::free_row`).
    #[test]
    fn a_node_opens_anew_more_often_than_its_group_has_rows() {
        fn opens<Grow: crate::table_growth::TableGrowth>(
            mut d: MulticastDispatcher<{ 4 * ADDRESSES_OF_A_NODE }, Grow>,
        ) {
            let rows = 4 * ADDRESSES_OF_A_NODE;
            let mut met = |zid, src, now_ms| {
                d.meet_join(heard(zid, src, sn0(), false, now_ms), |_, _| {})
                    .outcome
            };
            for nth in 0..4 * rows {
                let src = SocketAddr::new(SRC_A.ip(), 40_100 + nth as u16);
                let now_ms = 1_000 + nth as u64;
                assert_eq!(met(ZID_A, src, now_ms), JoinOutcome::Admitted, "{nth}");
            }
            assert_eq!(met(ZID_B, SRC_B, 1_200), JoinOutcome::Admitted);
            assert_eq!(d.active_peers(), 1 + ADDRESSES_OF_A_NODE);
        }
        opens(table());
        #[cfg(feature = "alloc")]
        opens(running_growing(
            MulticastConfig::new(LEASE_MS).scoping_members(),
        ));
    }

    /// A group whose rows are kept until what became of their member is told.
    fn kept<const N: usize>() -> MulticastDispatcher<N, FixedTable, MarkedRow> {
        let config = MulticastConfig::new(LEASE_MS).scoping_members();
        let mut d = MulticastDispatcher::new(config);
        assert_eq!(d.create(), OPEN_LINK);
        assert_eq!(d.notify_link_ready(), NO_LINK_DUTY);
        d
    }

    /// The member's JOIN, its arrival noted in its row: what came of it, and the row that was left.
    fn meets<const N: usize>(
        d: &mut MulticastDispatcher<N, FixedTable, MarkedRow>,
        (zid, src): (SessionZid, SocketAddr),
        now_ms: u64,
    ) -> (JoinOutcome, Option<usize>) {
        let met = d.meet_join(heard(zid, src, sn0(), false, now_ms), |_, _| {});
        if met.outcome == JoinOutcome::Admitted {
            let row = d.row_of(src).expect("it stands");
            d.told_at(row).expect("its row").0.set(true);
        }
        (met.outcome, met.left.map(|lost| usize::from(lost.row)))
    }

    /// The same where a row is kept from the member's arrival until its leave is told, as in a session whose
    /// program hears of its members: the node holds so many rows and no more, each that it left another's
    /// once told. In a full table it leaves an address for one that is to come only while it stands at a
    /// second: with one alone it is refused and stands on. Turned red by an address that is let go of only
    /// where its row is kept for nothing (`MulticastDispatcher::heard_first_at`), or by one let go of for no
    /// room (`MulticastDispatcher::meet_node`).
    #[test]
    fn a_node_whose_rows_are_kept_until_told_holds_a_few_too() {
        const ROWS: usize = 4 * ADDRESSES_OF_A_NODE;
        let full = JoinOutcome::Refused(JoinRefuse::PeerTableFull);
        let tells = |told: Option<&HeldMark>| told.expect("a row").0.set(false);
        let at = |nth: usize| SocketAddr::new(SRC_A.ip(), 40_100 + nth as u16);

        let mut d = kept::<ROWS>();
        for nth in 0..4 * ROWS {
            let (outcome, left) = meets(&mut d, (ZID_A, at(nth)), 1_000 + nth as u64);
            assert_eq!(outcome, JoinOutcome::Admitted, "{nth}");
            assert_eq!(left.is_some(), nth >= ADDRESSES_OF_A_NODE, "{nth}");
            if let Some(left) = left {
                tells(d.told_at(left));
            }
        }
        assert_eq!(d.active_peers(), ADDRESSES_OF_A_NODE);

        let mut d = kept::<2>();
        for of in [(ZID_A, SRC_A), (ZID_B, SRC_B)] {
            assert_eq!(meets(&mut d, of, 1_000), (JoinOutcome::Admitted, None));
        }
        assert_eq!(meets(&mut d, (ZID_A, SRC_C), 1_100), (full, None));
        assert!(d.row_of(SRC_A).is_some(), "it stands on");

        let mut d = kept::<2>();
        for of in [(ZID_A, SRC_A), (ZID_A, SRC_B)] {
            assert_eq!(meets(&mut d, of, 1_000), (JoinOutcome::Admitted, None));
        }
        let (outcome, left) = meets(&mut d, (ZID_A, SRC_C), 1_100);
        assert_eq!((outcome, d.active_peers()), (full, 1), "it stands at one");
        tells(left.and_then(|left| d.told_at(left)));
        assert_eq!(
            meets(&mut d, (ZID_A, SRC_C), 1_200).0,
            JoinOutcome::Admitted
        );
    }

    /// A node that stands at as many addresses as it may and is met at one another node stands at ends that
    /// node, told by the JOIN, and none of its own, and has the address at its next JOIN: one JOIN ends one
    /// member, so each is told. Turned red by an address of its own let go of by the same JOIN, which hid the
    /// other's end (`MulticastDispatcher::meet_join_behind`), or by one address more than it may have.
    #[test]
    fn a_node_at_as_many_addresses_as_it_may_hides_the_end_of_none() {
        let mut d = kept::<{ 4 * ADDRESSES_OF_A_NODE }>();
        assert_eq!(
            meets(&mut d, (ZID_B, SRC_B), 1_000).0,
            JoinOutcome::Admitted
        );
        let others = d.row_of(SRC_B);
        for nth in 0..ADDRESSES_OF_A_NODE as u16 {
            let at = SocketAddr::new(SRC_A.ip(), 40_100 + nth);
            let (outcome, left) = meets(&mut d, (ZID_A, at), 1_000 + u64::from(nth));
            assert_eq!((outcome, left), (JoinOutcome::Admitted, None), "{nth}");
        }
        let (outcome, left) = meets(&mut d, (ZID_A, SRC_B), 1_100);
        assert_eq!(left, others, "the other is told of");
        let full = JoinOutcome::Refused(JoinRefuse::PeerTableFull);
        assert_eq!((outcome, d.active_peers()), (full, ADDRESSES_OF_A_NODE));
        d.told_at(others.expect("it stood"))
            .expect("its row")
            .0
            .set(false);
        let (outcome, left) = meets(&mut d, (ZID_A, SRC_B), 1_200);
        assert_eq!(outcome, JoinOutcome::Admitted);
        assert!(left.is_some(), "its own, heard from least lately");
        assert_eq!(d.active_peers(), ADDRESSES_OF_A_NODE);
    }

    /// The nodes that fell silent are remembered and counted no longer among those that stand: one met past
    /// them has the first number, one of them that is heard again the next that is free, and a node that
    /// moves in a full table keeps its own. Who leaves says which number it had, once. Turned red by a
    /// number kept while its node stands nowhere (`MulticastDispatcher::gives_back`), or by one given back
    /// of a node that moves.
    #[test]
    fn a_node_is_numbered_among_those_that_stand() {
        let mut d = stands::<4>();
        let tag_at = |d: &Table<4>, src| d.row_of(src).and_then(|row| d.node_tag(row));
        let met = joins(&mut d, (ZID_B, SRC_B), None, 0, 1_000);
        assert_eq!(met.outcome, JoinOutcome::Admitted);
        assert_eq!([SRC_A, SRC_B].map(|src| tag_at(&d, src)), [1, 2].map(Some));
        let tag = d.sender_at(d.row_of(SRC_B).expect("it stands"));
        assert_eq!(d.node_tagged(tag), Some(2));
        let mut gone = Vec::new();
        for at_ms in [60_000, 120_000] {
            let fell = |fell: Lapsed| gone.extend(fell.lost.map(|lost| lost.node));
            d.sweep_with(at_ms, |_| {}, fell);
        }
        gone.sort_unstable();
        assert_eq!(gone, [1, 2], "each its own, once");
        assert_eq!(d.node_tagged(tag), None, "it stands nowhere");
        let met = joins(&mut d, (ZID_C, SRC_C), None, 0, 120_000);
        assert_eq!(met.outcome, JoinOutcome::Admitted);
        let back = joins(&mut d, (ZID_B, SRC_B), None, 0, 120_000);
        assert_eq!(back.outcome, JoinOutcome::Admitted);
        assert_eq!([SRC_C, SRC_B].map(|src| tag_at(&d, src)), [1, 2].map(Some));

        let mut d = stands::<1>();
        let moved = joins(&mut d, (ZID_A, SRC_B), None, 1, 2_000);
        assert_eq!(moved.left.map(|lost| lost.node), Some(0), "it stands on");
        assert_eq!(d.node_tag(0), Some(1));
    }

    /// The row of a node that is no member is another's once no row is free, and what was held of the
    /// node goes with it. Turned red by a row taken with nothing told of its node's lines
    /// (`MulticastDispatcher::takes_row`).
    #[test]
    fn a_row_taken_has_the_lines_of_its_last_node_let_go_of() {
        let mut d = stands::<1>();
        let tag = d.sender_at(0);
        assert_eq!(walks(&mut d, 1_001 + LEASE_MS).len(), 1);
        let met = joins(&mut d, (ZID_B, SRC_B), None, 0, 10_000);
        assert_eq!(met.outcome, JoinOutcome::Admitted);
        assert_eq!(
            (met.taken.sender, told(met.taken)),
            (tag, [Duty::CountLines, Duty::DropLines].into())
        );
        assert_eq!(told(met.duties), [Duty::Came]);
        assert_eq!(
            says(&mut d, SRC_A, 1, 10_000).judged,
            HeadIngest::UnknownPeer
        );
    }

    /// What a node of the stories below does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Does {
        /// Its JOIN states the next number of its life.
        Joins(usize),
        /// It starts again, by a JOIN that states the first number.
        Restarts(usize),
        Says(usize),
        /// The next thing it says is lost.
        Loses(usize),
        /// Nothing is heard of any for longer than a lease.
        Silence,
    }

    impl Does {
        fn node(self) -> usize {
            match self {
                Does::Joins(node) | Does::Restarts(node) | Does::Says(node) | Does::Loses(node) => {
                    node
                }
                Does::Silence => 0,
            }
        }
    }

    const NODES: [(SessionZid, SocketAddr); 3] = [(ZID_A, SRC_A), (ZID_B, SRC_B), (ZID_C, SRC_C)];

    /// The states of a node's machine and what it waits for, the life held of it, and whether one of its is
    /// doubted and it stood at more than one address.
    type KnownOf = (Vec<u8>, (Due, u8), (u32, u32, u32), [bool; 2]);

    /// What `d` holds of each node: none of one it does not know.
    fn known<const N: usize, W: MemberRow>(
        d: &MulticastDispatcher<N, FixedTable, W>,
    ) -> [Option<KnownOf>; 3] {
        NODES.map(|(zid, _)| {
            let node = &d.seat(d.home_of(&zid)?)?.node;
            let states = node.states().into_iter().map(|state| state as u8).collect();
            let marks = [node.doubts_former(), node.far.get()];
            Some((states, node.due(), node.life.get().read(), marks))
        })
    }

    /// Tell `way` to a table of `N` rows and to one with a row for each node, which forgets a node as the
    /// narrow one gives its row to another, and gives that row to none: each answers alike and holds the
    /// same of each node, and how many were forgotten and met again. The JOINs of all but the middle node
    /// say their life and how often it lost a word in it.
    fn told_alike<const N: usize>(way: &[Does]) -> usize {
        let (mut narrow, mut wide) = (table::<N>(), kept::<8>());
        narrow.note_joined(1_000, true);
        wide.note_joined(1_000, true);
        let mut next = [0u64; 3];
        let mut lives = [(1, 0), (0, 0), (100, 0)];
        let mut forgotten = [false; 3];
        let mut met_again = 0;
        let mut now_ms = 1_000;
        for does in way {
            now_ms += 10;
            let node = does.node();
            let (zid, src) = NODES[node];
            match does {
                Does::Joins(_) | Does::Restarts(_) => {
                    if matches!(does, Does::Restarts(_)) {
                        next[node] = 0;
                        lives[node] = (lives[node].0 + 1, 0);
                    }
                    let life = (node != 1).then_some(lives[node]);
                    let knew = NODES.map(|(zid, _)| narrow.home_of(&zid).is_some());
                    let met = joins(&mut narrow, (zid, src), life, next[node], now_ms);
                    if met.outcome == JoinOutcome::Refused(JoinRefuse::PeerTableFull) {
                        assert!(!knew[node], "{way:?}: one it knows");
                        continue;
                    }
                    let mut taken = Vec::new();
                    for (other, (zid, src)) in NODES.into_iter().enumerate() {
                        if knew[other] && narrow.home_of(&zid).is_none() {
                            let row = wide.peers.iter().position(|slot| slot.src == Some(src));
                            let row = row.expect("the wide one knows it");
                            let duties = wide.takes_row(row, None, now_ms);
                            taken.extend(told(duties.expect("its only row")));
                            wide.told_at(row).expect("its row").0.set(true);
                            forgotten[other] = true;
                        }
                    }
                    met_again += usize::from(core::mem::take(&mut forgotten[node]));
                    assert_eq!(told(met.taken), taken, "{way:?}");
                    let of_wide = joins(&mut wide, (zid, src), life, next[node], now_ms);
                    assert_eq!(met.outcome, of_wide.outcome, "{way:?}");
                    assert_eq!(told(met.duties), told(of_wide.duties), "{way:?}");
                }
                Does::Says(_) => {
                    let met = says(&mut narrow, src, next[node], now_ms);
                    let of_wide = says(&mut wide, src, next[node], now_ms);
                    assert_eq!(met.judged.verdict(), of_wide.judged.verdict(), "{way:?}");
                    assert_eq!(told(met.duties), told(of_wide.duties), "{way:?}");
                    next[node] += 1;
                }
                Does::Loses(_) => {
                    next[node] += 1;
                    lives[node].1 += 1;
                }
                Does::Silence => {
                    now_ms += LEASE_MS + 1;
                    let sorted = |mut found: Vec<(bool, Vec<Duty>)>| {
                        found.sort_by_key(|found| std::format!("{found:?}"));
                        found
                    };
                    let fell = sorted(walks(&mut narrow, now_ms));
                    assert_eq!(fell, sorted(walks(&mut wide, now_ms)), "{way:?}");
                }
            }
            assert_eq!(known(&narrow), known(&wide), "{way:?}");
            assert_eq!(narrow.ask_due(now_ms), wide.ask_due(now_ms), "{way:?}");
        }
        met_again
    }

    /// How many rows a table has says nothing of a node but when it is forgotten: whatever three nodes do, one
    /// of fewer rows than they are answers each word as one with a row for each that forgets them at the
    /// same times, and holds the same of each. So what is known of one node is known of any number of them.
    /// Turned red by a row given to another with its last node's machine told nothing and kept
    /// (`MulticastDispatcher::takes_row`). Of a node at one address: the addresses of one that stands at more
    /// make room for one another, which a wide table has no need of.
    #[test]
    fn a_narrow_table_is_a_wide_one_that_forgets() {
        const DEPTH: usize = 6;
        fn walk(way: &mut Vec<Does>, met_again: &mut [usize; 2]) {
            // The nodes are met in their order, the one that says no life behind one that does.
            let met = way.iter().filter(|does| **does != Does::Silence);
            let fresh = met.map(|does| does.node() + 1).max().unwrap_or(0);
            if way.len() == DEPTH {
                met_again[0] += told_alike::<1>(way);
                met_again[1] += told_alike::<2>(way);
                return;
            }
            // One never heard joins, as it begins or after something no one heard of it, and a second loss
            // or silence on end is as good as one.
            let nodes = (0..NODES.len()).take_while(|node| *node <= fresh);
            let each = nodes.flat_map(|node| {
                let of = [Does::Joins, Does::Loses, Does::Restarts, Does::Says];
                let of = of.map(|does| does(node)).into_iter();
                of.take(if node == fresh { 2 } else { 4 })
            });
            let last = way.last().copied();
            let again = |does: &Does| {
                let once = matches!(does, Does::Loses(_) | Does::Silence);
                once && last.unwrap_or(Does::Silence) == *does
            };
            let each = each.chain([Does::Silence]).filter(|does| !again(does));
            for does in each.collect::<Vec<_>>() {
                way.push(does);
                walk(way, met_again);
                way.pop();
            }
        }
        let mut met_again = [0; 2];
        walk(&mut Vec::new(), &mut met_again);
        assert!(
            met_again.iter().all(|times| *times != 0),
            "CONTROL: a node forgotten is met again: {met_again:?}"
        );
    }

    /// However many nodes had its row since, a node that returns is met as one never met: it is asked for
    /// its tokens where it said something before, and has the lines of none. The CONTROLs are the nodes
    /// between, each heard from its first word on and asked for nothing. Turned red by a node known
    /// first that is told by how many were let go of (`MulticastDispatcher::takes_row`).
    #[test]
    fn a_node_whose_row_others_had_is_asked_for_whatever_their_number() {
        for others in 1..=3u8 {
            let mut d = table::<1>();
            d.note_joined(1_000, true);
            let mut now_ms = 1_000 + LEASE_MS + 1;
            let mut meets = |id: u8, next| {
                let zid = SessionZid::from_array([id; 16]);
                let src = SocketAddr::new(SRC_A.ip(), id.into());
                let met = joins(&mut d, (zid, src), None, next, now_ms);
                assert_eq!(met.outcome, JoinOutcome::Admitted);
                let asked = d.ask_due(now_ms);
                now_ms += LEASE_MS + 1;
                assert_eq!(walks(&mut d, now_ms), [(true, vec![Duty::Went])]);
                (told(met.taken), told(met.duties), asked)
            };
            assert_eq!(meets(9, 0), (vec![], vec![Duty::Came], None));
            let taken = vec![Duty::CountLines, Duty::DropLines];
            for other in 1..=others {
                let first = (taken.clone(), vec![Duty::Came], None);
                assert_eq!(meets(other, 0), first, "CONTROL: {other} of {others}");
            }
            let back = vec![Duty::Came, Duty::LinesUnsure];
            let asked = (taken, back, Some(true));
            assert_eq!(meets(9, 3), asked, "past {others}");
        }
    }

    /// How many nodes the session had come to reach as a node came is read back whole where fewer came since
    /// than the seat's bits count, and else as a later count than it was, never as an earlier. Turned red by
    /// a count that is read as held, without the bits past it.
    #[cfg(feature = "sample-link-peer")]
    #[test]
    fn a_node_is_never_taken_for_one_that_came_before_it_did() {
        let d = stands::<2>();
        let tag = d.sender_at(0);
        for met in [1, 255, 256, 70_000, u32::MAX] {
            d.meets(tag, met);
            for since in [0, 1, 255] {
                let now = u32::wrapping_add(met, since);
                let read = d.met_at(tag, now);
                assert_eq!(read, Some(met.max(1)), "{met} and {since} since");
            }
            let now = met.wrapping_add(1_000);
            let read = d.met_at(tag, now).expect("a node that stands");
            let since = now.wrapping_sub(read);
            assert!(since < 256, "{met}: {since} since, and 1000 came");
        }
        assert_eq!(d.met_at(tag + 1, 9), None, "a seat no node has");
        assert_eq!(d.met_at(0, 9), None, "a link's peer");
    }

    /// A frame of a member let go of for terms the node does not share is read from nobody, where one of
    /// a member that was only silent is. Turned red by an address that rises by any frame
    /// (`MulticastDispatcher::judge_head`).
    #[test]
    fn a_member_of_unshared_terms_is_heard_by_no_frame() {
        let mut d = stands::<2>();
        let refused = HeardJoin {
            terms: JoinTerms::Refused { lets_go: true },
            ..heard(ZID_A, SRC_A, sn0(), false, 2_000)
        };
        let met = d.meet_join(refused, |_, _| {});
        let reason = met.left.map(|lost| lost.reason);
        assert_eq!(reason, Some(MulticastPeerLostReason::CapabilitiesChanged));
        assert_eq!(told(met.gone), [Duty::Went]);
        assert_eq!(
            says(&mut d, SRC_A, 1, 2_000).judged,
            HeadIngest::UnknownPeer
        );
        assert_eq!(d.active_peers(), 0);
    }
}
