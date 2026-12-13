// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::{first_bit_from, LegColumn, LegOwes, OwedLegs};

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

/// A column less another keeps the places the other does not owe at, across the words, and counts
/// the places that owe. CONTROL: the two columns share a place of each word. Turned red by a word
/// left unread, or by a place of the other alone counted or kept.
#[test]
fn a_column_less_another_keeps_the_places_the_other_does_not_owe_at() {
    let column = |places: &[usize]| {
        let mut owed = OwedLegs::<2, 1>::NONE;
        for at in places {
            assert_eq!(owed.owe(*at, LegOwes::Final), Some(1));
        }
        owed
    };
    let planned = column(&[0, 3, 64, 70]);
    let took = column(&[3, 70, 100]);
    assert_eq!(planned.less(&took), column(&[0, 64]));
    assert_eq!(planned.places_owing(), 4);
    assert_eq!(planned.less(&planned).places_owing(), 0);
    assert!(planned.less(&planned).is_empty());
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

/// The first bit set at or after a place is found in its own word and in the words after it, from
/// the place's own bit on, and none past the last word. The CONTROL is the first bit from place 0.
/// Turned red by a shift that keeps a bit below `from` in its word, a walk that does not go on to
/// the next word, or a place not put back together from its word and bit.
#[test]
fn the_first_bit_from_a_place_is_found_across_the_words() {
    let owed: [u64; 3] = [0x8000_0000_0000_0008, 0, 0x20];
    assert_eq!(first_bit_from(&owed, 0), Some(3), "CONTROL");
    assert_eq!(first_bit_from(&owed, 3), Some(3));
    assert_eq!(first_bit_from(&owed, 4), Some(63));
    assert_eq!(first_bit_from(&owed, 64), Some(133), "past an empty word");
    assert_eq!(first_bit_from(&owed, 134), None);
    assert_eq!(first_bit_from(&owed, 192), None, "past the words");
    assert_eq!(first_bit_from(&owed, usize::MAX), None);
    assert_eq!(first_bit_from(&[], 0), None);
}
