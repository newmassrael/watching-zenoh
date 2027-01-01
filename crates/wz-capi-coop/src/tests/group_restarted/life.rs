// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node whose JOINs say the number of the life it is in and how many declarations and retractions it
//! made in it that named no Interest (`docs/group-token-knowledge.md`), beside one whose JOINs say
//! neither. A life is a session of the node's: one that joins its group again goes on in it, by its
//! numbers and its count, and only a node that starts again is in another.

use super::*;
use crate::tests::group_wire::saying_life;

mod apart;
#[cfg(feature = "liveliness-get")]
mod gets;
#[cfg(feature = "push")]
mod numbers;

const LEASE_MS: u64 = 2_000;
/// How often a node says a JOIN.
const BEACON_MS: u64 = 200;
const THIRD: &str = "demo/alive/third";
const THIRD_AT: &str = "udp/198.51.100.8:40001";
const FOURTH_AT: &str = "udp/198.51.100.8:40002";
/// The Interest of another member's, which an answer named.
const OTHERS: u64 = 4_711;

struct Living {
    id: u8,
    at: &'static str,
    /// Whether its JOINs say its life.
    named: bool,
    life: u32,
    /// How many declarations and retractions it made in this life that named no Interest, heard or not.
    changes: u32,
    /// The next number of its reliable channel.
    next: u64,
    holds: Vec<(u64, &'static str)>,
    /// It reads no ask.
    deaf: bool,
}

impl Living {
    /// The node's first life, met at `at` by the JOIN it begins with.
    fn begins(world: &Hears, id: u8, at: &'static str, named: bool) -> Self {
        let node = Self::unheard(id, at, named);
        node.beacons(world);
        node
    }

    /// The node's first life, the JOIN it begins with lost.
    fn unheard(id: u8, at: &'static str, named: bool) -> Self {
        Self {
            id,
            at,
            named,
            life: 0x9abc_def0,
            changes: 0,
            next: 0,
            holds: Vec::new(),
            deaf: false,
        }
    }

    /// The node starts again at `at`, and nothing of that is heard yet.
    fn starts_again(&mut self, at: &'static str) {
        self.at = at;
        self.life += 1;
        self.changes = 0;
        self.next = 0;
        self.holds.clear();
    }

    fn join(&self) -> Vec<u8> {
        let join = join_of(self.id, LEASE_MS, self.next);
        if self.named {
            saying_life(join, self.life, self.changes)
        } else {
            join
        }
    }

    fn tells(&self, world: &Hears, datagram: &[u8]) {
        hand_in_from(&world.network, 1, self.at, datagram);
        world.turns.turn_of(3, 0);
    }

    fn beacons(&self, world: &Hears) {
        self.tells(world, &self.join());
    }

    /// The node says `frame` by its next number, and the session hears it where it `reaches`.
    fn says(&mut self, world: &Hears, reaches: bool, frame: impl Fn(u64) -> Vec<u8>) {
        let frame = frame(self.next);
        self.next += 1;
        if reaches {
            self.tells(world, &frame);
        }
    }

    fn declares(&mut self, world: &Hears, held: (u64, &'static str), reaches: bool) {
        self.holds.push(held);
        self.says_again(world, held, reaches);
    }

    /// It says a token it holds unasked.
    fn says_again(&mut self, world: &Hears, held: (u64, &'static str), reaches: bool) {
        self.changes += 1;
        self.says(world, reaches, |sn| token(sn, held, None));
    }

    fn takes_back(&mut self, world: &Hears, id: u64, reaches: bool) {
        self.holds.retain(|held| held.0 != id);
        self.changes += 1;
        self.says(world, reaches, |sn| retraction(sn, id));
    }

    /// It asks its group for tokens on `**`: the key declared under a number, the ask, and the number
    /// taken back, in one frame.
    fn asks(&mut self, world: &Hears) {
        const ASK: &[u8] =
            b"\x1e\x20\xff\xff\x03\x00\x02**\x39\x05\x58\xff\xff\x03\x1e\x01\xff\xff\x03";
        self.says(world, true, |sn| {
            let sn = u8::try_from(sn).ok().filter(|sn| *sn < 0x80);
            [&[0x25, sn.expect("a number of one byte")], ASK].concat()
        });
    }

    fn answers(&mut self, world: &Hears, ask: Ask) {
        if self.deaf {
            return;
        }
        for held in self.holds.clone().into_iter().filter(|_| ask.tokens) {
            self.says(world, true, |sn| token(sn, held, Some(ask.id)));
        }
        self.says(world, true, |sn| ends(sn, ask.id));
    }
}

/// The frame `sn` that takes back the token said by `id`.
fn retraction(sn: u64, id: u64) -> Vec<u8> {
    let said = fx::declare_envelope_undecl_token(fx::undecl_token(id));
    encode_frame_with_declare(sn, fx::stamped(said), true)
}

/// The nodes go on for `ms`: at which of them the session asked its group for tokens, by as many
/// Interests as that takes.
fn go_on(world: &mut Hears, nodes: &mut [Living], ms: u64) -> Vec<u64> {
    let mut asked = Vec::new();
    for ms in 1..=ms {
        world.passes_heard(1);
        if ms % BEACON_MS == 0 {
            nodes.iter().for_each(|node| node.beacons(world));
        }
        let asks = world.takes_asked();
        if asks.iter().any(|ask| ask.tokens) {
            asked.push(ms);
        }
        for ask in asks {
            for node in &mut *nodes {
                node.answers(world, ask);
            }
        }
    }
    asked
}

fn goes_on(world: &mut Hears, node: &mut Living, ms: u64) -> Vec<u64> {
    go_on(world, core::slice::from_mut(node), ms)
}

/// A session, and nodes in their first life that each hold one token by the id 1, all of it told and
/// nothing of it asked for any more. Their numbers are past those a life begins by.
fn settled<const N: usize>(
    nodes: [(u8, &'static str, bool, &'static str); N],
) -> (Hears, [Living; N]) {
    let mut world = Hears::opens(LEASE_MS);
    world.passes(1_500);
    let mut nodes = nodes.map(|(id, at, named, key)| {
        let mut node = Living::begins(&world, id, at, named);
        for _ in 0..10 {
            node.says(&world, true, |sn| ends(sn, OTHERS));
        }
        node.declares(&world, (1, key), true);
        node
    });
    go_on(&mut world, &mut nodes, 3 * LEASE_MS);
    let told = world.takes_told();
    assert_eq!(told.len(), N, "CONTROL: a token of each: {told:?}");
    let asked = go_on(&mut world, &mut nodes, LEASE_MS);
    assert_eq!(asked, [], "CONTROL: nothing is asked for any more");
    assert_eq!(world.takes_told(), [], "CONTROL: nothing more is told");
    (world, nodes)
}

fn settled_one(named: bool) -> (Hears, Living) {
    let (world, [node]) = settled([(NODE, OLD_AT, named, OLD)]);
    (world, node)
}

/// When each of `kind` was told of `key`.
fn times(told: &Told, kind: LivelinessSampleKind, key: &str) -> Vec<u64> {
    let of = told.iter().filter(|told| told.1 == kind && told.2 == key);
    of.map(|told| told.0).collect()
}

/// Whether `key`, which stood, stands after all that was told.
fn stands(told: &Told, key: &str) -> bool {
    told.iter()
        .rfind(|told| told.2 == key)
        .is_none_or(|told| told.1 == Put)
}

/// What was told, without when.
fn kinds(told: &Told) -> Vec<(LivelinessSampleKind, &str)> {
    told.iter().map(|told| (told.1, told.2.as_str())).collect()
}

/// What a node held is told gone as the JOIN of its next life is heard, wherever that comes from, and by
/// no answer: this one gives none. Of a node that says no life it is the lease of the one before that
/// ends it. Turned red by a life that is over left to its lease.
#[test]
fn a_life_that_is_over_ends_at_the_join_of_the_next() {
    for (at, named) in [
        (OLD_AT, false),
        (NEW_AT, false),
        (OLD_AT, true),
        (NEW_AT, true),
    ] {
        let case = format!("at {at}, named {named}");
        let (mut world, mut node) = settled_one(named);
        node.starts_again(at);
        node.deaf = true;
        node.beacons(&world);
        node.declares(&world, (2, NEW), true);
        goes_on(&mut world, &mut node, 2 * LEASE_MS);
        let told = world.takes_told();
        let (gone, there) = (times(&told, Delete, OLD), times(&told, Put, NEW));
        assert!(
            matches!(there[..], [at] if at <= SOON_MS) && stands(&told, NEW),
            "{case}: {told:?}"
        );
        let by = if named { SOON_MS } else { LEASE_MS + GONE_MS };
        assert!(
            matches!(gone[..], [at] if at <= by) && !stands(&told, OLD),
            "{case}: {told:?}"
        );
        if !named && at == NEW_AT {
            assert!(gone[0] > SOON_MS, "CONTROL: {case}: {told:?}");
        }
        SessionDrive::close(&*world.session);
    }
}

/// What a node declared in a life whose first JOIN was lost is asked for once, as the next one is heard,
/// whether the frame that said it came or not: it came by no life the session knew. Turned red by a life
/// that begins at a later number and is not asked, or by one asked again though it answered.
#[test]
fn what_a_life_said_ahead_of_its_first_join_heard_is_asked_for_once() {
    for (at, named, reaches) in [
        (OLD_AT, false, false),
        (NEW_AT, false, false),
        (OLD_AT, true, false),
        (NEW_AT, true, false),
        (OLD_AT, true, true),
        (NEW_AT, true, true),
    ] {
        let case = format!("at {at}, named {named}, reaches {reaches}");
        let (mut world, mut node) = settled_one(named);
        node.starts_again(at);
        node.declares(&world, (2, NEW), reaches);
        node.beacons(&world);
        let asked = goes_on(&mut world, &mut node, 2 * LEASE_MS);
        let told = world.takes_told();
        let (gone, there) = (times(&told, Delete, OLD), times(&told, Put, NEW));
        assert!(matches!(gone[..], [_]), "{case}: {told:?}");
        assert!(matches!(there[..], [_]), "{case}: {told:?}");
        assert!(stands(&told, NEW), "{case}: {told:?}");
        if named {
            assert!(
                gone[0] <= SOON_MS && there[0] <= SOON_MS,
                "{case}: {told:?}"
            );
            assert_eq!(asked.len(), 1, "{case}: {asked:?}");
        }
        SessionDrive::close(&*world.session);
    }
}

/// A node that goes to another address in its life holds on what it held: nothing is told, and nothing
/// asked, then or as the lease of the address it left ends, since its count says that nothing it said
/// there was missed. Turned red by a life read by the address it is heard at, or by the end of an
/// address taken for a hole.
#[test]
fn a_life_that_goes_to_another_address_goes_on() {
    for named in [false, true] {
        let (mut world, mut node) = settled_one(named);
        node.at = NEW_AT;
        node.beacons(&world);
        let asked = goes_on(&mut world, &mut node, 3 * LEASE_MS);
        let told = world.takes_told();
        assert!(stands(&told, OLD), "named {named}: {told:?}");
        if named {
            assert_eq!(told, []);
            assert_eq!(asked, []);
        }
        SessionDrive::close(&*world.session);
    }
}

/// What of a node's was not heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Missed {
    Values,
    Declaration,
    Retraction,
}

/// A number of a node's that was not heard is asked about where its next JOIN counts a declaration or a
/// retraction that was not heard either, once, and not where the count is the one heard, whether that
/// JOIN or a frame ahead of it shows the gap. Of a node that says no count each gap is asked about.
/// Turned red by a gap asked about though nothing was declared in it, or by a count that is not compared.
#[test]
fn a_gap_is_asked_about_where_a_change_was_in_it() {
    for missed in [Missed::Values, Missed::Declaration, Missed::Retraction] {
        for (named, by_frame) in [(false, false), (false, true), (true, false), (true, true)] {
            let case = format!("{missed:?}, named {named}, by a frame {by_frame}");
            let (mut world, mut node) = settled_one(named);
            match missed {
                Missed::Values => node.next += 3,
                Missed::Declaration => node.declares(&world, (2, NEW), false),
                Missed::Retraction => node.takes_back(&world, 1, false),
            }
            if by_frame {
                node.says(&world, true, |sn| ends(sn, OTHERS));
            }
            let asked = goes_on(&mut world, &mut node, 2 * LEASE_MS);
            let told = world.takes_told();
            let changed = match missed {
                Missed::Values => vec![],
                Missed::Declaration => vec![(Put, NEW)],
                Missed::Retraction => vec![(Delete, OLD)],
            };
            assert_eq!(kinds(&told), changed, "{case}");
            if named {
                let times = usize::from(missed != Missed::Values);
                assert_eq!(asked.len(), times, "{case}: {asked:?}");
            } else {
                assert!(!asked.is_empty(), "CONTROL: {case}");
            }
            SessionDrive::close(&*world.session);
        }
    }
}

/// A node whose link to the group was cut for less than its lease joins again in its life, by the
/// numbers and the count it had, and says what it holds again unasked, which both sides count. Nothing
/// is told, and nothing asked where that was heard; where it was lost one ask is the price. Either way a
/// declaration lost behind it is asked about still. Turned red by a token said again that one side
/// counts and the other does not.
#[test]
fn what_a_node_says_again_as_it_joins_again_is_counted() {
    for (named, reaches) in [(false, true), (false, false), (true, true), (true, false)] {
        let case = format!("named {named}, reaches {reaches}");
        let (mut world, mut node) = settled_one(named);
        world.passes(LEASE_MS / 4);
        node.beacons(&world);
        node.says_again(&world, (1, OLD), reaches);
        let asked = goes_on(&mut world, &mut node, LEASE_MS);
        assert_eq!(world.takes_told(), [], "{case}");
        if named || reaches {
            assert_eq!(asked.len(), usize::from(!reaches), "{case}: {asked:?}");
        } else {
            assert!(!asked.is_empty(), "CONTROL: {case}");
        }
        node.declares(&world, (2, NEW), false);
        let asked = goes_on(&mut world, &mut node, LEASE_MS);
        assert_eq!(kinds(&world.takes_told()), [(Put, NEW)], "{case}");
        if named {
            assert_eq!(asked.len(), 1, "{case}: {asked:?}");
        }
        SessionDrive::close(&*world.session);
    }
}

/// No word said again hides the end of what it says. A node's token is lost, its count tells of it at its
/// next JOIN and the answer brings it; the node joins again and says it again, which either side counts;
/// and it takes it back, which is lost: its count tells of that too, so it is asked once more and the
/// token is told gone. Were the word said again counted where it is heard alone, the counts would be the
/// same and the end hidden until the node's next word. Turned red by that count
/// (`MulticastDispatcher::change_heard`), or by an answer that names its ask counted as a change.
#[test]
fn a_token_said_again_hides_no_end_of_it_that_is_lost() {
    let (mut world, mut node) = settled_one(true);
    node.declares(&world, (2, NEW), false);
    let asked = goes_on(&mut world, &mut node, LEASE_MS);
    assert_eq!(asked.len(), 1, "the count tells of it: {asked:?}");
    assert_eq!(kinds(&world.takes_told()), [(Put, NEW)]);
    node.beacons(&world);
    for held in node.holds.clone() {
        node.says_again(&world, held, true);
    }
    node.takes_back(&world, 2, false);
    let asked = goes_on(&mut world, &mut node, LEASE_MS);
    assert_eq!(asked.len(), 1, "and of its end: {asked:?}");
    assert_eq!(kinds(&world.takes_told()), [(Delete, NEW)]);
    SessionDrive::close(&*world.session);
}

/// The key a node declares for an ask of its own and takes back behind it is no change of what it
/// declares: its JOINs count none, so whoever hears the ask counts none either, and a token of its lost
/// behind any number of asks is asked for and told. The CONTROL is the same with no ask heard. Turned red
/// by the two words counted as heard (`MulticastDispatcher::ask_heard`), or by the ask not told from
/// others (`interest_build::asks_by_own_number`).
#[test]
fn a_nodes_own_asks_hide_no_token_of_it_that_is_lost() {
    for asks in 0..3 {
        let (mut world, mut node) = settled_one(true);
        for _ in 0..asks {
            node.asks(&world);
        }
        let asked = goes_on(&mut world, &mut node, LEASE_MS);
        assert_eq!(asked, [], "{asks}: an ask of the node's is no change");
        node.declares(&world, (2, NEW), false);
        let asked = goes_on(&mut world, &mut node, LEASE_MS);
        assert_eq!(kinds(&world.takes_told()), [(Put, NEW)], "{asks}");
        assert_eq!(asked.len(), 1, "{asks}: {asked:?}");
        SessionDrive::close(&*world.session);
    }
}

/// What a node said ahead of the first JOIN of it that is heard is in the count of that JOIN, though it is
/// read behind it: a token of its lost next is asked for and told, whether it had asked its group before
/// the JOIN too or not. The CONTROL is the token said ahead, told at the JOIN with no answer. Turned red by
/// what is read so counted again (`multicast_rx::hand_unmet`).
#[test]
fn what_is_read_behind_the_join_that_counts_it_hides_no_token_lost() {
    for asks in 0..3 {
        let mut world = Hears::opens(LEASE_MS);
        world.passes(1_500);
        let mut node = Living::unheard(NODE, OLD_AT, true);
        node.declares(&world, (1, OLD), true);
        for _ in 0..asks {
            node.asks(&world);
        }
        node.beacons(&world);
        let told = world.takes_told();
        assert_eq!(kinds(&told), [(Put, OLD)], "CONTROL: {asks}, as it is met");
        goes_on(&mut world, &mut node, 3 * LEASE_MS);
        assert_eq!(world.takes_told(), [], "CONTROL: {asks}, nothing more");
        node.declares(&world, (2, NEW), false);
        let asked = goes_on(&mut world, &mut node, LEASE_MS);
        assert_eq!(kinds(&world.takes_told()), [(Put, NEW)], "{asks}");
        assert_eq!(asked.len(), 1, "{asks}: {asked:?}");
        SessionDrive::close(&*world.session);
    }
}

/// What a node declared or took back while it had no link to say it by took no number, and its count
/// tells of it all the same: the JOIN it is back with is asked about, once. No number shows that of a
/// node that says no count, so no scene of one is held here. Turned red by a count read only where a
/// number is missing.
#[test]
fn what_a_node_changed_while_it_was_cut_off_is_asked_about_once() {
    for (holds, changed) in [
        (vec![], [(Delete, OLD)]),
        (vec![(1, OLD), (2, NEW)], [(Put, NEW)]),
    ] {
        let (mut world, mut node) = settled_one(true);
        world.passes(LEASE_MS / 4);
        node.holds = holds;
        node.changes += 1;
        node.beacons(&world);
        let asked = goes_on(&mut world, &mut node, LEASE_MS);
        assert_eq!(kinds(&world.takes_told()), changed);
        assert_eq!(asked.len(), 1, "{changed:?}: {asked:?}");
        SessionDrive::close(&*world.session);
    }
}

/// A word of the life before that comes behind the JOIN of the next one ends nothing: a number that is
/// not the next one says of no life, so nothing is read before the node's next JOIN, whose count says
/// whether something was said in between. A JOIN of the life before that comes so changes nothing either.
/// Of a node that says no life the ask that follows sets right what such a word ended, by whichever number
/// it came: the words of the next life up to that one are not read, so an answer may be heard in part. Turned
/// red by the late retraction read, by what was not read left unasked, by an ask where the count is the one
/// heard, or by the end of an answer heard in part read as that of the whole (`TurnEnds::drops`).
#[test]
fn a_late_word_of_the_life_before_ends_nothing_of_the_next() {
    // From the first that is not the next of the next life.
    for (at, (named, says_more)) in (2..30).flat_map(|at| {
        [(false, false), (false, true), (true, false), (true, true)].map(|case| (at, case))
    }) {
        let case = format!("number {at}, named {named}, says more {says_more}");
        let (mut world, mut node) = settled_one(named);
        let (late_join, late) = (node.join(), retraction(at, 1));
        node.starts_again(OLD_AT);
        node.beacons(&world);
        node.declares(&world, (1, OLD), true);
        if named {
            node.tells(&world, &late_join);
        }
        node.tells(&world, &late);
        if says_more {
            node.declares(&world, (2, NEW), true);
        }
        let asked = goes_on(&mut world, &mut node, 2 * LEASE_MS);
        let told = world.takes_told();
        assert!(stands(&told, OLD), "{case}: {told:?}");
        let new = times(&told, Put, NEW);
        assert_eq!(new.len(), usize::from(says_more), "{case}: {told:?}");
        if named {
            assert_eq!(times(&told, Delete, OLD).len(), 1, "{case}: {told:?}");
            assert_eq!(times(&told, Put, OLD).len(), 1, "{case}: {told:?}");
            assert_eq!(asked.len(), usize::from(says_more), "{case}: {asked:?}");
        }
        SessionDrive::close(&*world.session);
    }
}

/// A life heard again past its lease goes on: what the silence ended is there at the JOIN that says the
/// life and the count held, and nothing is asked. Turned red by a return that waits for an answer, or by
/// a silence asked about though the count says that nothing was missed in it.
#[test]
fn a_life_heard_again_past_its_lease_goes_on_where_it_was() {
    for named in [false, true] {
        let (mut world, mut node) = settled_one(named);
        world.passes(2 * LEASE_MS);
        let told = world.takes_told();
        assert_eq!(
            kinds(&told),
            [(Delete, OLD)],
            "CONTROL: named {named}: {told:?}"
        );
        node.beacons(&world);
        let asked = goes_on(&mut world, &mut node, 2 * LEASE_MS);
        let told = world.takes_told();
        assert_eq!(kinds(&told), [(Put, OLD)], "named {named}: {told:?}");
        assert!(told[0].0 <= LEASE_MS, "named {named}: {told:?}");
        if named {
            assert!(told[0].0 <= SOON_MS, "{told:?}");
            assert_eq!(asked, []);
        }
        SessionDrive::close(&*world.session);
    }
}

/// In a group of a node that says its life and one that says none, each starts again: the lines of the
/// first end at its JOIN, and those of the other by the lease, as in a group of its own. Turned red by a
/// life of one node that is read of the other.
#[test]
fn each_node_of_a_mixed_group_is_read_by_what_it_says() {
    let (mut world, mut nodes) = settled([
        (NODE, OLD_AT, true, OLD),
        (NODE + 1, THIRD_AT, false, THIRD),
    ]);
    for (node, at) in nodes.iter_mut().zip([NEW_AT, FOURTH_AT]) {
        node.starts_again(at);
        node.deaf = true;
        node.beacons(&world);
    }
    go_on(&mut world, &mut nodes, 2 * LEASE_MS);
    let told = world.takes_told();
    let (first, other) = (times(&told, Delete, OLD), times(&told, Delete, THIRD));
    assert!(matches!(first[..], [at] if at <= SOON_MS), "{told:?}");
    assert!(
        matches!(other[..], [at] if at > SOON_MS && at <= LEASE_MS + GONE_MS),
        "{told:?}"
    );
    assert_eq!(told.len(), 2, "{told:?}");
    SessionDrive::close(&*world.session);
}
