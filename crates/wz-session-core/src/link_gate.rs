// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A gate on each link an entity's live traffic crosses, closed when the link comes up and opened
//! once the history that link owes the entity is in: a subscriber's history get of the node at the
//! link's far end has ended, or a publisher has answered that node's history get. Until then the
//! entity sends or takes no live sample on the link, so a node that joins late reads the history
//! first and the live samples after it, with no live sample in between that the history would
//! repeat or overtake.
//!
//! Upstream has no such gate: zenoh's advanced subscriber holds a new source's live samples back
//! while a history get is out and hands them on in order once it ends
//! (`zenoh-ext/src/advanced_subscriber.rs` @
//! `if state.last_delivered.is_none() && states.global_pending_queries != 0 {`), and its publisher
//! sends on every link at once. A gate here does not hold: what a closed gate stops is not sent or
//! not taken, and a gate whose history never ends opens at its deadline.
//!
//! The gates of one entity are rows of a fixed table ([`LinkGates`]), each named by a [`GateKey`].
//! The two ends name theirs apart, because a second link to a node that is reached already stops
//! nothing of the first. A sender knows the link each sample goes on, so its gates are the links'
//! ([`publishers`]) and the new link alone takes nothing. A receiver knows the node a sample came
//! from and not the link, so its gates are the nodes', and one that stands open stays open for as
//! long as any link reaches the node.
//!
//! A row is closed with a ticket ([`GateTicket`]) that alone opens it, so the end of the history
//! of a link that went down does not open the gate of the link that came up to the same node after
//! it. Nothing here allocates or reads a clock: time is the caller's, in milliseconds of one clock.

use crate::peer_target::MAX_PEER_ID_BYTES;

pub mod publishers;

/// What a gate is named by: a node's identity zero-padded to [`MAX_PEER_ID_BYTES`], as
/// [`crate::peer_target::names_node`] compares one, or a link's number ([`key_of_link`]). One table
/// holds keys of one kind alone.
pub type GateKey = [u8; MAX_PEER_ID_BYTES];

/// The key of the link its engine numbers `link`, a number no other link of the session has.
pub fn key_of_link(link: u64) -> GateKey {
    (u128::from(link)).to_le_bytes()
}

/// What a gate says of the live traffic it names now ([`LinkGates::admits`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// The gate stands open: the traffic passes.
    Open,
    /// The gate is closed, the history it waits for not yet in: the traffic is stopped.
    Closed,
    /// No gate names the key: a link whose coming up the entity has not met yet.
    Unknown,
}

/// What opens one closing of one gate ([`LinkGates::close`]): its row and the generation the
/// closing took, as one word a get's tag carries ([`Self::word`]), which is never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateTicket {
    row: u16,
    generation: u32,
}

impl GateTicket {
    /// The bits [`Self::word`] takes at most.
    pub const WORD_BITS: u32 = u16::BITS + u32::BITS;

    /// The ticket as one word: the row in the low sixteen bits, the generation above them. Never
    /// zero, as no closing takes generation zero.
    pub fn word(self) -> u64 {
        u64::from(self.row) | (u64::from(self.generation) << u16::BITS)
    }

    /// The ticket [`Self::word`] made `word` of; `None` for a word no ticket makes.
    pub fn of_word(word: u64) -> Option<Self> {
        let generation = u32::try_from(word >> u16::BITS).ok()?;
        if generation == 0 {
            return None;
        }
        Some(Self {
            row: word as u16,
            generation,
        })
    }
}

/// Why a gate could not be closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateRefusal {
    /// Every row of the table names another key.
    Full,
}

/// One row of a table of gates.
#[derive(Debug, Clone, Copy)]
enum Gate {
    Free,
    /// Open, since the closing that took `generation` or since it was met open and took one.
    Open {
        key: GateKey,
        generation: u32,
    },
    Closed {
        key: GateKey,
        until_ms: u64,
        generation: u32,
    },
}

impl Gate {
    /// The key and the generation this row holds.
    fn held(&self) -> Option<(&GateKey, u32)> {
        match self {
            Gate::Free => None,
            Gate::Open { key, generation }
            | Gate::Closed {
                key, generation, ..
            } => Some((key, *generation)),
        }
    }

    /// Whether this row is the one of `key`.
    fn names(&self, key: &GateKey) -> bool {
        self.held().is_some_and(|(named, _)| named == key)
    }
}

/// The place of the row of `rows` that names `key`.
///
/// The rules of a table are written on its rows as a slice, this one out of line: the tables of a
/// session's publishers and of its subscribers differ in their length alone, and one body reads
/// and writes both.
#[inline(never)]
fn naming(rows: &[Gate], key: &GateKey) -> Option<usize> {
    rows.iter().position(|gate| gate.names(key))
}

/// The row of `rows` that names `key`.
fn row_mut<'r>(rows: &'r mut [Gate], key: &GateKey) -> Option<&'r mut Gate> {
    let place = naming(rows, key)?;
    rows.get_mut(place)
}

/// The row of `rows` that names `key`, else a free one, with its place.
#[inline(never)]
fn place_of<'r>(rows: &'r mut [Gate], key: &GateKey) -> Option<(usize, &'r mut Gate)> {
    let place =
        naming(rows, key).or_else(|| rows.iter().position(|gate| matches!(gate, Gate::Free)))?;
    rows.get_mut(place).map(|gate| (place, gate))
}

/// The generation after `generation`, never zero.
fn next_of(generation: u32) -> u32 {
    match generation.wrapping_add(1) {
        0 => 1,
        next => next,
    }
}

/// [`LinkGates::close`], the table's last `generation`.
#[inline(never)]
fn close(
    rows: &mut [Gate],
    generation: &mut u32,
    key: GateKey,
    until_ms: u64,
) -> Result<GateTicket, GateRefusal> {
    let (row, gate) = place_of(rows, &key).ok_or(GateRefusal::Full)?;
    *generation = next_of(*generation);
    *gate = Gate::Closed {
        key,
        until_ms,
        generation: *generation,
    };
    Ok(GateTicket {
        row: row as u16,
        generation: *generation,
    })
}

/// [`LinkGates::forget`].
#[inline(never)]
fn forget(rows: &mut [Gate], key: &GateKey) -> bool {
    match row_mut(rows, key) {
        Some(gate) => {
            *gate = Gate::Free;
            true
        }
        None => false,
    }
}

/// [`LinkGates::admission`].
#[inline(never)]
fn admission(rows: &[Gate], key: &GateKey, now_ms: u64) -> Admission {
    match naming(rows, key).and_then(|place| rows.get(place)) {
        None => Admission::Unknown,
        Some(&Gate::Closed { until_ms, .. }) if now_ms < until_ms => Admission::Closed,
        Some(_) => Admission::Open,
    }
}

/// [`LinkGates::admits`].
#[inline(never)]
fn admits(rows: &mut [Gate], key: &GateKey, now_ms: u64) -> Admission {
    let Some(gate) = row_mut(rows, key) else {
        return Admission::Unknown;
    };
    match *gate {
        Gate::Closed {
            key,
            until_ms,
            generation,
        } if now_ms >= until_ms => {
            *gate = Gate::Open { key, generation };
            Admission::Open
        }
        Gate::Closed { .. } => Admission::Closed,
        Gate::Open { .. } | Gate::Free => Admission::Open,
    }
}

/// The gates of one entity, a row for each key it met, `N` rows at most.
#[derive(Debug, Clone)]
pub struct LinkGates<const N: usize> {
    rows: [Gate; N],
    /// The generation the last row closed or met open took, never zero once one was taken.
    generation: u32,
}

impl<const N: usize> Default for LinkGates<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> LinkGates<N> {
    /// No gate.
    pub const fn new() -> Self {
        assert!(
            N <= u16::MAX as usize,
            "a ticket names a row in sixteen bits"
        );
        Self {
            rows: [Gate::Free; N],
            generation: 0,
        }
    }

    /// Close the gate of `key`, a link newly come up, until `until_ms` at the latest:
    /// the ticket that opens it. A gate already closed is closed anew, so the ticket of the closing
    /// before opens nothing; refused when no row is free.
    pub fn close(&mut self, key: GateKey, until_ms: u64) -> Result<GateTicket, GateRefusal> {
        close(&mut self.rows, &mut self.generation, key, until_ms)
    }

    /// Let the traffic of `key` pass from now on, a link the entity met before its history was
    /// asked of every node, unless a gate names it already: whether a row names it after.
    pub fn open_known(&mut self, key: GateKey) -> bool {
        match place_of(&mut self.rows, &key) {
            Some((_, gate)) => {
                if matches!(gate, Gate::Free) {
                    self.generation = next_of(self.generation);
                    *gate = Gate::Open {
                        key,
                        generation: self.generation,
                    };
                }
                true
            }
            None => false,
        }
    }

    /// Open the gate `ticket` closed, if no later closing or forgetting took its row: whether it
    /// opened.
    pub fn open(&mut self, ticket: GateTicket) -> bool {
        let Some(gate) = self.rows.get_mut(usize::from(ticket.row)) else {
            return false;
        };
        match *gate {
            Gate::Closed {
                key, generation, ..
            } if generation == ticket.generation => {
                *gate = Gate::Open { key, generation };
                true
            }
            _ => false,
        }
    }

    /// The ticket of the gate that names `key` as it stands: of a closed one, the ticket that opens
    /// it; of an open one, a ticket that opens nothing and still names the gate
    /// ([`Self::key_of`]), for a history asked once more with nothing stopped for it.
    pub fn ticket_of(&self, key: &GateKey) -> Option<GateTicket> {
        let row = naming(&self.rows, key)?;
        let (_, generation) = self.rows.get(row)?.held()?;
        Some(GateTicket {
            row: row as u16,
            generation,
        })
    }

    /// The key of the gate `ticket` names, open or closed, if no later closing or forgetting took
    /// its row.
    pub fn key_of(&self, ticket: GateTicket) -> Option<GateKey> {
        let (key, generation) = self.rows.get(usize::from(ticket.row))?.held()?;
        (generation == ticket.generation).then_some(*key)
    }

    /// Let go of the gate of `key`, its link gone: whether one named it. A link that comes up to
    /// it again meets no gate, and is closed anew.
    pub fn forget(&mut self, key: &GateKey) -> bool {
        forget(&mut self.rows, key)
    }

    /// What the gate of `key` says of its traffic at `now_ms`, read without writing: a closed
    /// gate whose deadline has come reads open, as [`Self::admits`] would leave it. For a reader
    /// that holds the table shared, as a put decided under a shared hold of its session does.
    pub fn admission(&self, key: &GateKey, now_ms: u64) -> Admission {
        admission(&self.rows, key, now_ms)
    }

    /// Let go of every row but the gates still closed at `now_ms`: for an entity to which an open
    /// gate and no gate say the same, a sender that lets every link no gate names pass, so a row
    /// that opened does not keep the place of a link that comes up after it. The ticket of a row
    /// let go of opens nothing.
    pub fn retain_closed(&mut self, now_ms: u64) {
        for gate in &mut self.rows {
            if !matches!(*gate, Gate::Closed { until_ms, .. } if now_ms < until_ms) {
                *gate = Gate::Free;
            }
        }
    }

    /// What the gate of `key` says of its traffic at `now_ms`: a closed gate whose deadline has
    /// come stands open from here on.
    pub fn admits(&mut self, key: &GateKey, now_ms: u64) -> Admission {
        admits(&mut self.rows, key, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(byte: u8) -> GateKey {
        let mut peer = [0u8; MAX_PEER_ID_BYTES];
        peer[0] = byte;
        peer
    }

    #[test]
    fn a_node_no_gate_names_is_unknown() {
        let mut gates = LinkGates::<2>::new();
        assert_eq!(gates.admits(&node(1), 0), Admission::Unknown);
    }

    #[test]
    fn a_closed_gate_stops_its_node_alone_until_its_ticket_opens_it() {
        let mut gates = LinkGates::<2>::new();
        let ticket = gates.close(node(1), 100).unwrap();
        assert_eq!(gates.admits(&node(1), 10), Admission::Closed);
        assert_eq!(gates.admits(&node(2), 10), Admission::Unknown);
        assert_eq!(gates.key_of(ticket), Some(node(1)));
        assert!(gates.open(ticket));
        assert_eq!(gates.admits(&node(1), 10), Admission::Open);
        assert!(!gates.open(ticket), "a ticket opens its closing once");
    }

    /// The ticket read off a gate that stands: a closed one's opens it, as the closing's own does,
    /// and an open one's names the gate and opens nothing, whichever way the gate came to be open.
    /// Turned red by `LinkGates::ticket_of` that takes a new generation, `LinkGates::open_known`
    /// that takes none, or `LinkGates::key_of` that reads a closed gate alone.
    #[test]
    fn the_ticket_of_a_gate_that_stands_names_it_and_opens_a_closed_one_alone() {
        let mut gates = LinkGates::<3>::new();
        assert!(gates.open_known(node(2)));
        assert_eq!(gates.ticket_of(&node(1)), None);
        let closing = gates.close(node(1), 100).unwrap();
        assert_eq!(gates.ticket_of(&node(1)), Some(closing));
        assert!(gates.open(closing));
        for key in [node(1), node(2)] {
            let again = gates.ticket_of(&key).expect("a row names it");
            assert_eq!(gates.key_of(again), Some(key));
            assert_eq!(GateTicket::of_word(again.word()), Some(again));
            assert!(!gates.open(again), "it is open already");
            assert_eq!(gates.admits(&key, 0), Admission::Open);
            assert!(gates.forget(&key));
            assert_eq!(gates.key_of(again), None, "its row was let go of");
        }
    }

    /// A link's number is its key whole. Turned red by `key_of_link` that keeps part of it.
    #[test]
    fn two_links_have_two_keys() {
        assert_ne!(key_of_link(1), key_of_link(2));
        assert_ne!(key_of_link(1), key_of_link(1 | (1 << 63)));
    }

    #[test]
    fn a_closed_gate_opens_at_its_deadline() {
        let mut gates = LinkGates::<1>::new();
        let ticket = gates.close(node(1), 100).unwrap();
        assert_eq!(gates.admits(&node(1), 99), Admission::Closed);
        assert_eq!(gates.admits(&node(1), 100), Admission::Open);
        assert!(!gates.open(ticket), "the deadline opened it already");
    }

    #[test]
    fn the_ticket_of_an_earlier_closing_opens_nothing() {
        let mut gates = LinkGates::<1>::new();
        let first = gates.close(node(1), 100).unwrap();
        let second = gates.close(node(1), 200).unwrap();
        assert_ne!(first, second);
        assert!(!gates.open(first));
        assert_eq!(gates.admits(&node(1), 10), Admission::Closed);
        assert!(gates.open(second));
    }

    #[test]
    fn a_forgotten_gate_is_opened_by_no_ticket_of_it() {
        let mut gates = LinkGates::<1>::new();
        let ticket = gates.close(node(1), 100).unwrap();
        assert!(gates.forget(&node(1)));
        assert!(!gates.forget(&node(1)), "nothing names it any more");
        assert_eq!(gates.admits(&node(1), 10), Admission::Unknown);
        // The row goes to the next node, and the old ticket opens nothing of it.
        let next = gates.close(node(2), 100).unwrap();
        assert!(!gates.open(ticket));
        assert_eq!(gates.admits(&node(2), 10), Admission::Closed);
        assert!(gates.open(next));
    }

    #[test]
    fn a_full_table_refuses_a_closing_and_a_known_node() {
        let mut gates = LinkGates::<1>::new();
        gates.close(node(1), 100).unwrap();
        assert_eq!(gates.close(node(2), 100), Err(GateRefusal::Full));
        assert!(!gates.open_known(node(2)));
        assert_eq!(gates.admits(&node(2), 10), Admission::Unknown);
    }

    #[test]
    fn a_known_node_is_open_and_keeps_a_gate_that_names_it() {
        let mut gates = LinkGates::<2>::new();
        assert!(gates.open_known(node(1)));
        assert_eq!(gates.admits(&node(1), 0), Admission::Open);
        gates.close(node(2), 100).unwrap();
        assert!(gates.open_known(node(2)));
        assert_eq!(
            gates.admits(&node(2), 0),
            Admission::Closed,
            "a node met before keeps the gate a link of it closed"
        );
    }

    #[test]
    fn a_ticket_is_one_word_that_is_never_zero() {
        let mut gates = LinkGates::<3>::new();
        gates.close(node(1), 1).unwrap();
        let ticket = gates.close(node(2), 1).unwrap();
        assert_ne!(ticket.word(), 0);
        assert!(ticket.word() < 1 << GateTicket::WORD_BITS);
        assert_eq!(GateTicket::of_word(ticket.word()), Some(ticket));
        assert_eq!(GateTicket::of_word(0), None);
        assert_eq!(
            GateTicket::of_word(5),
            None,
            "generation zero is no closing's"
        );
        assert_eq!(GateTicket::of_word(u64::MAX), None);
    }

    #[test]
    fn an_admission_read_shared_opens_nothing_and_says_what_admits_says() {
        let mut gates = LinkGates::<2>::new();
        gates.close(node(1), 100).unwrap();
        assert!(gates.open_known(node(2)));
        assert_eq!(gates.admission(&node(1), 99), Admission::Closed);
        assert_eq!(gates.admission(&node(1), 100), Admission::Open);
        assert_eq!(gates.admission(&node(2), 0), Admission::Open);
        assert_eq!(gates.admission(&node(3), 0), Admission::Unknown);
        // The shared read past the deadline wrote nothing: an earlier time reads it closed still.
        assert_eq!(gates.admission(&node(1), 50), Admission::Closed);
        assert_eq!(gates.admits(&node(1), 50), Admission::Closed);
    }

    #[test]
    fn retaining_the_closed_rows_frees_the_open_and_the_lapsed() {
        let mut gates = LinkGates::<3>::new();
        let lapsing = gates.close(node(1), 100).unwrap();
        let standing = gates.close(node(2), 300).unwrap();
        assert!(gates.open_known(node(3)));
        gates.retain_closed(200);
        assert_eq!(gates.admission(&node(1), 0), Admission::Unknown);
        assert_eq!(gates.admission(&node(3), 0), Admission::Unknown);
        assert_eq!(gates.admission(&node(2), 200), Admission::Closed);
        assert!(
            !gates.open(lapsing),
            "a row let go of is opened by no ticket of it"
        );
        // The freed rows take the next links.
        gates.close(node(4), 400).unwrap();
        gates.close(node(5), 400).unwrap();
        assert_eq!(gates.close(node(6), 400), Err(GateRefusal::Full));
        assert!(gates.open(standing));
    }

    #[test]
    fn the_generation_skips_zero_as_it_wraps() {
        let mut gates = LinkGates::<1>::new();
        gates.generation = u32::MAX;
        let ticket = gates.close(node(1), 1).unwrap();
        assert_eq!(ticket.generation, 1);
        assert!(gates.open(ticket));
    }
}
