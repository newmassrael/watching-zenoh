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
    generated!(member_life_verdict, member_life, member_join);
}

/// What a number a member states says of the life it is in.
pub(crate) use generated::member_life_verdict::MemberLifeVerdict as MemberLife;

/// Whether a member whose JOIN states `sent` next on the ring of `sn_res` goes on in the life of which
/// `heard` was heard last and whose last JOIN stated `stated`. One nothing was heard of is unknown.
pub(crate) fn member_life(sn_res: u8, sent: Sn, heard: Option<Sn>, stated: u32) -> MemberLife {
    // Of a ring of 63 bits the low 32 are read, which lie as near one another as the numbers do.
    let word = |sn: Sn| sn::to_wire(sn) as u32;
    heard.map_or(MemberLife::Unknown, |heard| {
        let ring = word(sn::mask_from_res(sn_res));
        generated::member_life::member_life(word(sent), word(heard), stated, ring)
    })
}

#[cfg(test)]
mod tests {
    use super::generated::member_life::member_life as judged;
    use super::{member_life, MemberLife};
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
        let last = sn::mask_from_res(0);
        let zero = sn::from_wire(0);
        assert_eq!(member_life(0, zero, Some(last), 0x7e), MemberLife::Same);
        let heard = Some(sn::from_wire(3));
        assert_eq!(member_life(0, zero, heard, 0x7f), MemberLife::Same);
        assert_eq!(member_life(0, zero, heard, 0), MemberLife::Unknown);
        assert_eq!(member_life(0, zero, None, 0), MemberLife::Unknown);
    }
}
