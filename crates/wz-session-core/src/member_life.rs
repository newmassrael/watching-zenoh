// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a member of a multicast group goes on in the life it was heard in last: the answer of the
//! SCE `algorithm` document `sources/algorithms/member_life.scxml`, which says by what, and the one
//! place it is asked by the numbers a JOIN states.

use crate::sn::{self, Sn};

mod generated {
    // Emitted by the xtask (`regen_statecharts_and_pools`) into one directory, so each unit names
    // the others it uses as `super::<unit>`.
    macro_rules! generated {
        ($($name:ident),* $(,)?) => {
            $(
                #[allow(dead_code, clippy::all)]
                pub(super) mod $name {
                    include!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../out/wz-session-core/",
                        stringify!($name),
                        ".rs"
                    ));
                }
            )*
        };
    }
    generated!(
        member_life_verdict,
        member_numbers_schema,
        member_near,
        member_life,
        member_join,
        member_join_was,
    );
}

/// What a number a member states says of the life it is in.
pub(crate) use generated::member_life_verdict::MemberLifeVerdict as MemberLife;

/// The numbers of a node's reliable channel held at one address of its.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Numbers {
    /// The one heard last, or the one before the next its JOIN stated.
    pub heard: Sn,
    /// The low bits of the next one its last JOIN stated.
    pub stated: u32,
}

/// What a JOIN says of the life its node is in, of one that says it
/// (`crate::multicast_join::JoinLife`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaidLife {
    /// The number of the life, never 0.
    pub number: u32,
    /// How often what the node declares changed in it.
    pub changes: u32,
}

/// The life held of a node that says the number of its own: each number 0 of one that says none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeldLife {
    number: u32,
    /// How many of its changes were heard, and stated by its JOINs ([`Self::count`]), and [`ASKED`].
    changes: u32,
    /// The number of the life held before it.
    last: u32,
}

/// The ring the changes of a life are counted on (`sources/algorithms/member_join.scxml`).
const CHANGES_RING: u32 = u32::MAX >> 1;
/// Beside the count, in its word: an ask was heard since the last change, whose key was taken out of it.
const ASKED: u32 = CHANGES_RING + 1;

impl HeldLife {
    /// The number of the life, the word of its changes, and the number of the life before it.
    #[cfg(any(test, feature = "test-doors"))]
    pub(crate) fn read(self) -> (u32, u32, u32) {
        (self.number, self.changes, self.last)
    }

    /// One more change of the life was heard.
    pub(crate) fn changed(self) -> Self {
        self.counts(1)
    }

    fn count(self) -> u32 {
        self.changes & CHANGES_RING
    }

    /// An ask by a number of its sender's own was heard: the key declared under it just before and taken
    /// back just behind is the ask's, and no change of the life, but each of the two is heard as one. Another
    /// by the same number behind it, before that is taken back, is of the same two.
    pub(crate) fn asked(self) -> Self {
        if self.number == 0 || self.changes & ASKED != 0 {
            return self;
        }
        let counted = self.counts(2_u32.wrapping_neg());
        Self {
            changes: counted.changes | ASKED,
            ..counted
        }
    }

    fn counts(self, more: u32) -> Self {
        let changes = self.changes.wrapping_add(more) & CHANGES_RING;
        if self.number == 0 {
            self
        } else {
            Self { changes, ..self }
        }
    }

    /// The life held behind a JOIN that says `said`, read as `life`.
    pub(crate) fn after(self, said: Option<SaidLife>, life: MemberLife) -> Self {
        let Some(SaidLife { number, changes }) = said else {
            return Self::default();
        };
        let begun = |last| Self {
            number,
            changes: changes & CHANGES_RING,
            last,
        };
        match life {
            MemberLife::Before => self,
            MemberLife::Other => begun(self.number),
            MemberLife::Unknown | MemberLife::UnknownNamed => begun(0),
            MemberLife::Same | MemberLife::SameMissed | MemberLife::SameSkipped => {
                let ahead = changes.wrapping_sub(self.count()) & CHANGES_RING;
                if ahead > CHANGES_RING >> 1 {
                    self
                } else {
                    begun(self.last)
                }
            }
        }
    }
}

/// What of a node a word of it is read by: the life held, and the numbers held at the address the word
/// came from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Held {
    /// The life held; none of a node not met.
    pub life: HeldLife,
    /// The node was met at that address last.
    pub last: bool,
    /// The numbers held of the node there, `None` where it was not met.
    pub numbers: Option<Numbers>,
    /// Those held there before its last JOIN read as unknown, till a frame went on from that JOIN.
    pub was: Option<Numbers>,
    /// Those held at the address it was met at last, where that is another.
    pub since: Option<Numbers>,
}

/// What a JOIN or a frame says of the life held, as `group_member.scxml` is given it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Judged {
    pub life: MemberLife,
    pub was: MemberLife,
}

/// Of a ring of 63 bits the low 32 are read, which lie as near one another as the numbers do.
fn word(sn: Sn) -> u32 {
    sn::to_wire(sn) as u32
}

/// Whether a member whose JOIN states `sent` next, or whose frame is `sent`, on the ring `ring`, goes on
/// in the life `held` is of. One nothing was heard of is unknown.
pub(crate) fn member_life(ring: Sn, sent: Sn, held: Option<Numbers>) -> MemberLife {
    held.map_or(MemberLife::Unknown, |Numbers { heard, stated }| {
        generated::member_life::member_life(word(sent), word(heard), stated, word(ring))
    })
}

/// Whether the two numbers lie as near one another on the ring `ring` as one count leaves them while a row
/// is kept: those of two addresses that count apart do not (`sources/algorithms/member_join_was.scxml`).
#[cfg(wz_group_counts_loss)]
pub(crate) fn one_count(ring: Sn, one: Sn, other: Sn) -> bool {
    let (one, other, ring) = (word(one), word(other), word(ring));
    let apart = (one.wrapping_sub(other) & ring).min(other.wrapping_sub(one) & ring);
    apart <= generated::member_near::member_near(ring)
}

/// `numbers` as the documents take them.
fn given(numbers: Option<Numbers>) -> generated::member_numbers_schema::MemberNumbersSchemaPayload {
    generated::member_numbers_schema::MemberNumbersSchemaPayload {
        held: numbers.is_some(),
        heard: numbers.map_or(0, |numbers| word(numbers.heard)),
        stated: numbers.map_or(0, |numbers| numbers.stated),
    }
}

/// What a JOIN that states `sent` next on the ring `ring` and says `said` of its life says of the life
/// `held`: the answers of `sources/algorithms/member_join.scxml` and `member_join_was.scxml`.
pub(crate) fn judge_join(said: Option<SaidLife>, sent: Sn, ring: Sn, held: Held) -> Judged {
    let SaidLife { number, changes } = said.unwrap_or(SaidLife {
        number: 0,
        changes: 0,
    });
    let (sent, ring) = (word(sent), word(ring));
    let at = given(held.numbers);
    Judged {
        life: generated::member_join::member_join(
            number,
            changes,
            held.life.number,
            held.life.count(),
            held.life.last,
            held.last,
            at,
            sent,
            ring,
        ),
        was: generated::member_join_was::member_join_was(
            number,
            held.life.number,
            held.last,
            at,
            given(held.was),
            given(held.since),
            sent,
            ring,
        ),
    }
}

/// What a frame numbered `sent` on the ring `ring`, from the address its node was met at last, says of the
/// life `held` (`member_frame_schema.scxml`).
pub(crate) fn judge_frame(sent: Sn, ring: Sn, held: Held) -> Judged {
    Judged {
        life: member_life(ring, sent, held.numbers),
        was: member_life(ring, sent, held.was),
    }
}

#[cfg(test)]
mod count_tests;

#[cfg(test)]
mod tests {
    use super::generated::member_life::member_life as judged;
    use super::{
        judge_frame, judge_join, member_life, Held, HeldLife, Judged, MemberLife, Numbers, SaidLife,
    };
    use crate::sn;

    /// How far `to` is past `from` on the ring of `ring`, negative behind it.
    fn past(to: u32, from: u32, ring: u32) -> i64 {
        let size = i64::from(ring) + 1;
        let ahead = (i64::from(to) - i64::from(from)).rem_euclid(size);
        if ahead > size / 2 {
            ahead - size
        } else {
            ahead
        }
    }

    /// The rule told of places on a line, and not of masked differences as the document has it.
    fn told(sent: u32, heard: u32, stated: u32, ring: u32) -> MemberLife {
        let near = (i64::from(ring) / 2).min(65_536);
        match past(sent, heard, ring) {
            1 => MemberLife::Same,
            ahead if (2..=near).contains(&ahead) => MemberLife::SameMissed,
            behind if (-near..=0).contains(&behind) => {
                if (1..=near).contains(&past(sent, stated, ring)) {
                    MemberLife::Same
                } else {
                    MemberLife::Unknown
                }
            }
            _ => MemberLife::Unknown,
        }
    }

    /// Every number of the least ring a JOIN states, against every one heard and every one stated.
    /// Turned red by any term of the document taken away, or a bound of it moved by one.
    #[test]
    fn every_number_of_the_least_ring_is_read_as_the_rule_says() {
        let ring = sn::to_wire(sn::mask_from_res(0)) as u32;
        assert_eq!(ring, 0x7f, "the ring of 7 bits");
        let mut read = [0_u32; 3];
        for sent in 0..=ring {
            for heard in 0..=ring {
                for stated in 0..=ring {
                    let life = judged(sent, heard, stated, ring);
                    let want = told(sent, heard, stated, ring);
                    assert_eq!(life, want, "sent {sent} heard {heard} stated {stated}");
                    if let Some(count) = read.get_mut(usize::from(life.to_underlying())) {
                        *count += 1;
                    }
                }
            }
        }
        assert!(read.iter().all(|&count| count > 0), "CONTROL: {read:?}");
    }

    /// The same at the edges of every ring a JOIN may state, where the numbers are too many to walk:
    /// each side of the number heard, of the one stated, of the furthest either may lie, and of the
    /// ring's own end. Turned red by `near` read off the ring alone.
    #[test]
    fn the_edges_of_every_ring_are_read_as_the_rule_says() {
        for sn_res in 0..=3 {
            let ring = sn::to_wire(sn::mask_from_res(sn_res)) as u32;
            let near = (ring >> 1).min(65_536);
            let edges = [0, 1, near, ring >> 1, ring];
            let around = |from: u32| {
                edges.into_iter().flat_map(move |edge| {
                    [edge.wrapping_sub(1), edge, edge.wrapping_add(1)]
                        .into_iter()
                        .flat_map(move |off| [from.wrapping_add(off), from.wrapping_sub(off)])
                        .map(move |at| at & ring)
                })
            };
            for heard in around(0) {
                for stated in around(heard) {
                    for sent in around(heard).chain(around(stated)) {
                        assert_eq!(
                            judged(sent, heard, stated, ring),
                            told(sent, heard, stated, ring),
                            "sent {sent} heard {heard} stated {stated} of {ring:#x}"
                        );
                    }
                }
            }
        }
    }

    /// Each event of a member's machine is one region's to answer, and that region answers it in each of
    /// its states: no state is left in which something the node said or let pass is met by nothing.
    /// Turned red by a state's transition taken away with no other of its region left for the event.
    #[test]
    fn every_state_of_a_member_answers_every_event_of_its_region() {
        use crate::group_member::{GroupMemberEvent as E, GROUP_MEMBER_TABLES as TABLES};
        use sce_rust_runtime::{EventId, StateId, TransitionId};
        let state = |at: usize| StateId(at as u16);
        let states = || (0..TABLES.states.len()).map(state);
        let regions = || states().filter(|&at| TABLES.is_compound(at));
        assert_eq!(regions().count(), 2, "its life, and what is known of it");
        let rows = TABLES.selection.as_ref().expect("the machine's selection");
        let answers = |leaf: StateId, event: EventId| {
            (0..TABLES.transitions.len()).any(|at| {
                let transition = TransitionId(at as u16);
                rows.enables(transition, event)
                    && TABLES
                        .transition(transition)
                        .source()
                        .is_some_and(|from| from == leaf || TABLES.is_descendant(leaf, from))
            })
        };
        let mut pairs = 0;
        for event in 0..E::ID_Null.0 {
            let event = EventId(event);
            let answered: std::vec::Vec<StateId> = regions()
                .filter(|&region| {
                    states().any(|leaf| {
                        TABLES.is_atomic(leaf)
                            && TABLES.is_descendant(leaf, region)
                            && answers(leaf, event)
                    })
                })
                .collect();
            let [region] = answered[..] else {
                panic!("{event:?} is answered by {answered:?}");
            };
            for leaf in states().filter(|&at| TABLES.is_atomic(at)) {
                if TABLES.is_descendant(leaf, region) {
                    assert!(answers(leaf, event), "{event:?} in {leaf:?}");
                    pairs += 1;
                }
            }
        }
        assert!(pairs > usize::from(E::ID_Null.0), "CONTROL: {pairs}");
    }

    /// The machine a member's row holds is its document's own transition body, not the tables' walk
    /// over it, whose engine each row would hold beside what it says of its node. Turned red by a
    /// document that says something no printed body runs.
    #[test]
    fn a_members_machine_is_printed_as_its_own_body() {
        assert!(matches!(
            crate::group_member::GROUP_MEMBER_FORM,
            sce_rust_runtime::MachineForm::Compiled
        ));
    }

    /// A JOIN that states 0 is read as any other: of a member that counts on past its ring's end it is
    /// the next number, and of one whose JOIN comes late, or that sent nothing, it says nothing of
    /// another life. A member nothing was heard of is unknown. Turned red by 0 read apart, or by a
    /// member with no number read as one that goes on.
    #[test]
    fn the_number_zero_is_no_case_of_its_own() {
        let ring = sn::mask_from_res(0);
        let zero = sn::from_wire(0);
        let life = |heard, stated| member_life(ring, zero, Some(Numbers { heard, stated }));
        assert_eq!(life(ring, 0x7e), MemberLife::Same);
        assert_eq!(life(sn::from_wire(3), 0x7f), MemberLife::Same);
        assert_eq!(life(sn::from_wire(3), 0), MemberLife::Unknown);
        assert_eq!(member_life(ring, zero, None), MemberLife::Unknown);
    }

    fn numbers(heard: u64, stated: u32) -> Option<Numbers> {
        let heard = sn::from_wire(heard);
        Some(Numbers { heard, stated })
    }

    /// Of a node that says no number of its life the address it was met at last tells by its numbers, and
    /// by those held before while they are kept; another address by its own, as the ones `was` is read
    /// by. Turned red by either read at the other, or by a node met nowhere read as one that goes on.
    #[test]
    fn a_join_is_read_by_the_numbers_of_the_address_it_came_from() {
        let ring = sn::mask_from_res(2);
        let read = |last, numbers, was| {
            let life = HeldLife::default();
            let held = Held {
                life,
                last,
                numbers,
                was,
                since: None,
            };
            let Judged { life, was } = judge_join(None, sn::from_wire(7), ring, held);
            (life, was)
        };
        use MemberLife::{Same, SameMissed, Unknown};
        assert_eq!(read(true, numbers(6, 6), None), (Same, Unknown));
        assert_eq!(read(true, numbers(4, 4), None), (SameMissed, Unknown));
        assert_eq!(
            read(true, numbers(900, 800), numbers(6, 6)),
            (Unknown, Same)
        );
        assert_eq!(read(false, numbers(6, 6), None), (Unknown, Same));
        assert_eq!(read(false, numbers(4, 4), None), (Unknown, SameMissed));
        assert_eq!(read(false, None, None), (Unknown, Unknown));
        let held = Held {
            life: HeldLife::default(),
            last: false,
            numbers: None,
            was: None,
            since: None,
        };
        let met = judge_join(None, sn::from_wire(7), ring, held);
        assert_eq!((met.life, met.was), (Unknown, Unknown));
    }

    /// A node back at an address by the number it left it with goes on there where that is past what it said
    /// at the address it was met at since, and where the numbers of the two are further apart than one count
    /// leaves them. Turned red by a JOIN read by the numbers of its own address alone, by one read by those
    /// of another count, or by a bound of `member_near.scxml` moved by one.
    #[test]
    fn a_join_from_an_address_left_goes_on_from_what_was_said_since() {
        let ring = sn::mask_from_res(2);
        let read = |since| {
            let held = Held {
                life: HeldLife::default(),
                last: false,
                numbers: numbers(6, 7),
                was: None,
                since,
            };
            judge_join(None, sn::from_wire(7), ring, held).was
        };
        use MemberLife::{Same, Unknown};
        let round = sn::to_wire(ring) + 1;
        let near = 65_536;
        let apart = [6 + near + 1, round + 6 - near - 1].map(|heard| numbers(heard, heard as u32));
        for goes_on in [None, numbers(5, 6), numbers(6, 7), apart[0], apart[1]] {
            assert_eq!(read(goes_on), Same, "{goes_on:?}");
        }
        let near = [6 + near, round + 6 - near].map(|heard| numbers(heard, heard as u32));
        for over in [
            numbers(7, 7),
            numbers(9, 8),
            numbers(900, 800),
            near[0],
            near[1],
        ] {
            assert_eq!(read(over), Unknown, "{over:?}");
        }
    }

    /// A node that went on at an address since its last JOIN there is in the life it had there, though the
    /// number heard of it elsewhere is near and past what it states: it counts apart at each. One that states
    /// no number past what was heard there is told by the other address. Turned red by the number of the last
    /// address read of any JOIN, or by a bound of what goes on moved by one (`member_join_was.scxml`).
    #[test]
    fn a_node_that_went_on_at_an_address_is_read_by_that_one() {
        let ring = sn::mask_from_res(2);
        let read = |sent, stated| {
            let held = Held {
                life: HeldLife::default(),
                last: false,
                numbers: numbers(6, stated),
                was: None,
                since: numbers(900, 800),
            };
            judge_join(None, sn::from_wire(sent), ring, held).was
        };
        use MemberLife::{Same, SameMissed, Unknown};
        assert_eq!(read(7, 6), Same);
        assert_eq!(read(8, 6), SameMissed);
        for (sent, stated) in [(7, 7), (8, 8), (6, 5), (5, 4)] {
            assert_eq!(read(sent, stated), Unknown, "{sent} after {stated}");
        }
    }

    /// One that says the number is told by it at whichever address, and by no number of its channel but
    /// one missed. Turned red by an address read first, or a life kept behind a JOIN of another.
    #[test]
    fn a_join_that_says_its_life_is_read_by_it() {
        use MemberLife::{Before, Other, Same, SameMissed, SameSkipped, Unknown, UnknownNamed};
        let ring = sn::mask_from_res(2);
        let says = |number, changes| Some(SaidLife { number, changes });
        let read = |said, life, last, numbers| {
            let held = Held {
                life,
                last,
                numbers,
                was: None,
                since: None,
            };
            let judged = judge_join(said, sn::from_wire(7), ring, held);
            assert_eq!(judged.was, Unknown);
            (judged.life, life.after(said, judged.life))
        };
        let (met, held) = read(says(5, 1), HeldLife::default(), true, numbers(6, 6));
        assert_eq!(met, UnknownNamed);
        for last in [true, false] {
            assert_eq!(read(says(5, 1), held, last, numbers(6, 6)), (Same, held));
            assert_eq!(read(says(5, 1), held, last, numbers(4, 4)).0, SameSkipped);
            assert_eq!(read(says(5, 1), held, last, None), (Same, held));
        }
        assert_eq!(read(says(5, 0), held, true, numbers(6, 6)), (Same, held));
        let (missed, more) = read(says(5, 2), held, true, numbers(6, 6));
        assert_eq!((missed, more), (SameMissed, held.changed()));
        let (other, next) = read(says(6, 0), held, true, numbers(6, 6));
        assert_eq!(other, Other);
        assert_eq!(read(says(5, 1), next, true, numbers(6, 6)), (Before, next));
        let (unsaid, none) = read(None, held, true, numbers(6, 6));
        assert_eq!((unsaid, none), (Unknown, HeldLife::default()));
        assert_eq!(
            none.changed(),
            none,
            "of one that says no life nothing is counted"
        );
    }

    #[test]
    fn a_frame_is_read_by_the_numbers_held_and_by_those_before() {
        let ring = sn::mask_from_res(2);
        let held = Held {
            life: HeldLife::default(),
            last: true,
            numbers: numbers(900, 901),
            was: numbers(6, 6),
            since: None,
        };
        let read = |sent| judge_frame(sn::from_wire(sent), ring, held);
        assert_eq!(read(901).life, MemberLife::Same);
        assert_eq!(read(7).was, MemberLife::Same);
        assert_eq!(read(9).was, MemberLife::SameMissed);
    }
}
