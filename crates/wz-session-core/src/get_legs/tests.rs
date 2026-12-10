// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::{LegColumn, LegOutcome, LegOutcomes, LegOwes, OwedLegs};

/// Each group's count is kept by its place: a member's Final takes from its own group's, the bit
/// clearing at the last, a group's loss ends its own count alone, and a group past the column's
/// count of groups, or a place past its words, is refused. Turned red by a `take` that ends the
/// count of a group other than the one at its place.
#[test]
fn each_groups_count_is_kept_by_its_place() {
    let mut owed = OwedLegs::<1, 2>::NONE;
    assert_eq!(owed.owe(4, LegOwes::Members(2)), Some(2));
    assert_eq!(owed.owe(9, LegOwes::Members(3)), Some(3));
    assert_eq!(owed.owe(12, LegOwes::Members(1)), None, "a third group");
    assert_eq!(owed.owe(64, LegOwes::Final), None, "past the column");
    assert!(owed.answer(4));
    assert_eq!((owed.group_finals(4), owed.group_finals(9)), (1, 3));
    assert!(owed.answer(4));
    assert!(!owed.owes(4), "the last member's Final clears the bit");
    assert!(!owed.answer(4), "and one after it is stray");
    assert_eq!(owed.take(9), 3, "a lost group ends its own count");
    assert!(owed.is_empty());
    assert_eq!(
        owed.owe(12, LegOwes::Members(1)),
        Some(1),
        "a freed count is taken again"
    );
}

/// A column of two words owes a place of its second word as it owes one of its first, and refuses
/// the first place past both, with nothing changed. Turned red by a walk held to the first word (a
/// leg of the second refused or read as owed nothing), or a place past the words taken.
#[test]
fn a_place_of_the_last_word_is_owed_and_the_first_past_it_is_refused() {
    let mut owed = OwedLegs::<2, 1>::NONE;
    assert_eq!(owed.owe(127, LegOwes::Final), Some(1));
    assert!(owed.owes(127));
    assert!(!owed.owes(126), "CONTROL: a place not asked");
    assert!(!owed.is_empty());
    assert_eq!(owed.owe(128, LegOwes::Final), None, "past the column");
    assert!(!owed.owes(128));
    assert_eq!(owed.take(127), 1);
    assert!(
        owed.is_empty(),
        "nothing owed once the last word's leg is taken"
    );
}

/// The walk of the places that owe finds each owed place from where it starts, across the words,
/// and none past the last; an empty column owes none. Turned red by a walk that misses the bits of
/// a later word, returns a place before where it starts, or names a place that owes nothing.
#[test]
fn the_walk_of_the_owing_places_finds_each_from_where_it_starts() {
    let empty = OwedLegs::<2, 1>::NONE;
    assert_eq!(
        empty.next_owed(0),
        None,
        "CONTROL: an empty column owes nothing"
    );
    let mut owed = OwedLegs::<2, 1>::NONE;
    for at in [3, 64, 127] {
        assert_eq!(owed.owe(at, LegOwes::Final), Some(1));
    }
    assert_eq!(owed.next_owed(0), Some(3));
    assert_eq!(owed.next_owed(3), Some(3));
    assert_eq!(owed.next_owed(4), Some(64), "the next word's first bit");
    assert_eq!(owed.next_owed(65), Some(127));
    assert_eq!(owed.next_owed(128), None, "past the words");
    let mut walked = [0usize; 3];
    let (mut from, mut seen) = (0, 0);
    while let Some(at) = owed.next_owed(from) {
        walked[seen] = at;
        seen += 1;
        from = at + 1;
    }
    assert_eq!((seen, walked), (3, [3, 64, 127]));
}

/// Each outcome of an issue's record is marked apart: a mark of one outcome at a place is no mark
/// of another there, taking it leaves the others, and clearing one outcome clears it alone. Turned
/// red by a record whose operations read one row whatever the outcome (`marks` indexed by
/// anything but `outcome`), or a `clear` that clears every row.
#[test]
fn each_outcome_of_an_issue_is_marked_apart_from_the_others() {
    let mut legs = LegOutcomes::<2>::NONE;
    assert!(legs.note(LegOutcome::Planned, 3));
    assert!(legs.note(LegOutcome::Took, 3));
    assert!(legs.note(LegOutcome::Group, 70));
    assert!(!legs.note(LegOutcome::Planned, 3), "marked once");
    assert!(legs.has(LegOutcome::Planned, 3) && legs.has(LegOutcome::Took, 3));
    assert!(
        !legs.has(LegOutcome::Ended, 3),
        "CONTROL: an outcome not marked"
    );
    assert!(!legs.has(LegOutcome::Group, 3) && !legs.has(LegOutcome::Planned, 70));
    assert!(legs.take(LegOutcome::Took, 3));
    assert!(!legs.take(LegOutcome::Took, 3), "taken once");
    assert!(
        legs.has(LegOutcome::Planned, 3),
        "taking one outcome leaves the other"
    );
    assert!(legs.is_empty(LegOutcome::Took) && !legs.is_empty(LegOutcome::Planned));
    legs.clear(LegOutcome::Group);
    assert!(legs.is_empty(LegOutcome::Group));
    assert!(
        legs.has(LegOutcome::Planned, 3),
        "clearing one outcome leaves the others"
    );
}

/// The walk of one outcome finds each of its places in order across the words and none of another
/// outcome's, and a place past the words is never marked. Turned red by a `next` that reads another
/// outcome's row, stops at the first word, or a `note` that marks a place past the words.
#[test]
fn the_walk_of_an_outcome_finds_its_places_alone_across_the_words() {
    let mut legs = LegOutcomes::<2>::NONE;
    for at in [1, 64, 127] {
        assert!(legs.note(LegOutcome::Untaken, at));
    }
    assert!(legs.note(LegOutcome::Answered, 2));
    assert!(!legs.note(LegOutcome::Untaken, 128), "past the words");
    let mut walked = [0usize; 3];
    let (mut from, mut seen) = (0, 0);
    while let Some(at) = legs.next(LegOutcome::Untaken, from) {
        walked[seen] = at;
        seen += 1;
        from = at + 1;
    }
    assert_eq!((seen, walked), (3, [1, 64, 127]));
    assert_eq!(legs.next(LegOutcome::Answered, 0), Some(2));
    assert_eq!(legs.next(LegOutcome::Answered, 3), None);
    assert_eq!(
        LegOutcomes::<2>::NONE.next(LegOutcome::Planned, 0),
        None,
        "CONTROL: an empty record walks nothing"
    );
}
