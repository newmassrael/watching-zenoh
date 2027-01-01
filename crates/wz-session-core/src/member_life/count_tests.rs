// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The count a node states in its JOINs of its declarations that name no Interest, where it goes round,
//! and the number 0, which says no life. A node counts on 32 bits and what is held of it on 31
//! (`sources/algorithms/member_join.scxml`).

use super::{judge_join, Held, HeldLife, MemberLife, Numbers, SaidLife, CHANGES_RING};
use crate::sn;

/// The number of the life the node is in.
const LIFE: u32 = 5;

/// What a JOIN that says `said` is read as of a node held as `life`, none of whose numbers was missed,
/// and the life held behind it.
fn joins(said: SaidLife, life: HeldLife) -> (MemberLife, HeldLife) {
    let held = Held {
        life,
        last: true,
        numbers: Some(Numbers {
            heard: sn::from_wire(6),
            stated: 6,
        }),
        was: None,
        since: None,
    };
    let judged = judge_join(Some(said), sn::from_wire(7), sn::mask_from_res(2), held);
    (judged.life, life.after(Some(said), judged.life))
}

/// A JOIN of the node's life that states `changes` words.
fn states(changes: u32) -> SaidLife {
    SaidLife {
        number: LIFE,
        changes,
    }
}

/// A node met by a JOIN that states `changes` words.
fn met_at(changes: u32) -> HeldLife {
    let (life, held) = joins(states(changes), HeldLife::default());
    assert_eq!(life, MemberLife::UnknownNamed, "CONTROL: it is met");
    held
}

/// Across each place a count goes round, of the 31 bits held and of the 32 stated: a word heard is no
/// word missed, one lost is, once, and a JOIN that comes late from before the turn says nothing.
/// Turned red by a count compared at the width it is stated at (`HeldLife::after`,
/// `HeldLife::changed`), by one of the two alone, by a lesser count read as one missed, or by an ask of
/// the node's own that leaves a word counted (`HeldLife::asked`).
#[test]
fn the_words_of_a_life_are_counted_on_where_the_count_goes_round() {
    use MemberLife::{Same, SameMissed};
    for last in [CHANGES_RING, u32::MAX] {
        for before in 0..3 {
            let first = last - before;
            let mut held = met_at(first);
            for word in 1..=5 {
                let count = first.wrapping_add(word);
                let heard = held.changed();
                let case = std::format!("{first:#x} and {word}");
                assert_eq!(joins(states(count), heard), (Same, heard), "heard, {case}");
                assert_eq!(joins(states(count), held), (SameMissed, heard), "{case}");
                let late = states(count.wrapping_sub(1));
                assert_eq!(joins(late, heard), (Same, heard), "late, {case}");
                // Its key declared, one ask on it or the two of one message, and the key taken back.
                let asked = heard.changed().asked().changed();
                assert_eq!(asked, heard, "an ask of the node's is none, {case}");
                let both = heard.changed().asked().asked();
                assert_eq!(both.changed(), heard, "two on one key are none, {case}");
                assert_eq!(joins(states(count.wrapping_sub(1)), both).0, Same, "{case}");
                held = heard;
            }
        }
    }
}

/// Up to half of the ring ahead a count is of words missed, and past it of a JOIN that came late.
/// Turned red by the bound of `member_join.scxml` moved, or by one of `HeldLife::after` that is not
/// the same.
#[test]
fn a_count_is_ahead_up_to_half_of_its_ring() {
    use MemberLife::{Same, SameMissed};
    let half = CHANGES_RING >> 1;
    for at in [0, 1, half, CHANGES_RING] {
        let held = met_at(at);
        let furthest = states(at.wrapping_add(half));
        assert_eq!(
            joins(furthest, held),
            (SameMissed, met_at(furthest.changes))
        );
        let late = states(at.wrapping_add(half + 1));
        assert_eq!(joins(late, held), (Same, held), "{at:#x}");
    }
}

/// The number 0 is the number of no life: a JOIN that says it is read as one that says none, whatever
/// it states beside it, of a node that says none by the numbers of its channel, and of one that says
/// its own as of another life, not known which. Turned red by 0 taken for a number
/// (`member_join.scxml`).
#[test]
fn the_number_zero_says_no_life() {
    for changes in [0, 1, CHANGES_RING, u32::MAX] {
        let none = SaidLife { number: 0, changes };
        let (life, _) = joins(none, HeldLife::default());
        assert_eq!(life, MemberLife::Same, "by its numbers, {changes:#x}");
        let (life, _) = joins(none, met_at(changes));
        assert_eq!(life, MemberLife::Unknown, "{changes:#x}");
    }
}
