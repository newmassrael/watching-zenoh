// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::vec::Vec;

use super::{first_bit_from, LegColumn, LegNote, LegNotes, LegOwes, LegPlaces, OwedLegs};

/// Each group's count is kept by its place: a member's Final takes from its own group's, the bit
/// clearing at the last, a group's loss ends its own count alone, and a group past the column's
/// count of groups, or a place past its words, is refused. Turned red by an `end` that ends the
/// count of a group other than the one at its place.
#[test]
fn each_groups_count_is_kept_by_its_place() {
    let mut owed = OwedLegs::<1, 2>::NONE;
    assert_eq!(owed.owe(4, LegOwes::Members(2)), Some(2));
    assert_eq!(owed.owe(9, LegOwes::Members(3)), Some(3));
    assert_eq!(owed.owe(12, LegOwes::Members(1)), None, "a third group");
    assert_eq!(owed.owe(64, LegOwes::Final), None, "past the column");
    assert!(owed.end(4, false));
    assert_eq!((owed.group_finals(4), owed.group_finals(9)), (1, 3));
    assert!(owed.end(4, false));
    assert!(!owed.owes(4), "the last member's Final clears the bit");
    assert!(!owed.end(4, false), "and one after it is stray");
    assert!(owed.end(9, true), "a lost group ends its own count");
    assert_eq!(owed.group_finals(9), 0);
    assert!(owed.is_empty());
    assert_eq!(
        owed.owe(12, LegOwes::Members(1)),
        Some(1),
        "a freed count is taken again"
    );
    assert_eq!(
        owed.owe(9, LegOwes::Members(2)),
        Some(2),
        "and so is the other: no ended group keeps a count"
    );
}

/// A group owes no more than the bound says, and a bound past what it owes, or on a link or on a group
/// that ended, changes nothing. Turned red by a bound that raises a count, or by one that leaves the
/// bit of a group that owes nothing.
#[cfg(feature = "session-multicast")]
#[test]
fn a_group_owes_no_more_than_its_bound() {
    let mut owed = OwedLegs::<1, 2>::NONE;
    assert_eq!(owed.owe(4, LegOwes::Members(3)), Some(3));
    assert_eq!(owed.owe(9, LegOwes::Final), Some(1));
    for (most, changes, left) in [(4, false, 3), (3, false, 3), (1, true, 1), (0, true, 0)] {
        assert_eq!(owed.at_most(4, most), changes, "{most}");
        assert_eq!(owed.group_finals(4), left, "{most}");
    }
    assert!(!owed.owes(4), "it owes nothing, and its bit says so");
    assert!(!owed.at_most(4, 0), "an ended group");
    assert!(!owed.at_most(9, 0), "a link");
    assert!(owed.owes(9));
}

/// The counts that still owe stay found when a group before them ends, by its last Final, its loss or
/// its legs taken back. CONTROL: each count is read before anything ends. Turned red by a walk of the
/// counts that stops at an entry that ended, past which it reads nothing, or by a column read as asked
/// of no group once its first group ended (`asks_group` of the count and not of the place).
#[test]
fn a_groups_count_is_found_after_a_group_before_it_ended() {
    let ends: [fn(&mut OwedLegs<1, 3>); 3] = [
        |owed| assert!(owed.end(2, false)),
        |owed| assert!(owed.end(2, true)),
        |owed| owed.take_links(&[1 << 2]),
    ];
    for end in ends {
        let mut owed = OwedLegs::<1, 3>::NONE;
        for (place, members) in [(2, 1), (5, 4), (7, 3)] {
            assert_eq!(owed.owe(place, LegOwes::Members(members)), Some(members));
            assert_eq!(owed.group_finals(place), members, "CONTROL");
        }
        end(&mut owed);
        assert_eq!([2, 5, 7].map(|at| owed.group_finals(at)), [0, 4, 3]);
        owed.take_links(&[1 << 5 | 1 << 7]);
        assert!(owed.is_empty());
        for place in [1, 3, 4] {
            assert_eq!(owed.owe(place, LegOwes::Members(1)), Some(1));
        }
    }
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
    assert!(owed.end(127, true));
    assert!(!owed.end(127, true), "nothing owed is no leg ended");
    assert!(
        owed.is_empty(),
        "nothing owed once the last word's leg is taken"
    );
}

/// The set of `places`, each put in it once.
fn set_of<const WORDS: usize>(places: &[usize]) -> LegPlaces<WORDS> {
    let mut set = LegPlaces::NONE;
    for &at in places {
        assert!(set.insert(at), "a place of its own");
    }
    set
}

/// A set holds the places put in it and no other, one of its last word as one of its first; it
/// refuses a place it holds and the first place past its words, with nothing changed, and takes the
/// places of its words alone of a longer set put in it. Turned red by a walk held to the first word,
/// by a place told put in twice, or by a place past the words taken.
#[test]
fn a_set_holds_the_places_put_in_it_and_no_other() {
    let mut set = set_of::<2>(&[3, 127]);
    assert!(set.contains(3) && set.contains(127));
    assert!(!set.contains(4), "CONTROL: a place not put in");
    assert!(!set.insert(3), "in it already");
    assert!(!set.insert(128) && !set.contains(128), "past its words");
    assert_eq!((set.len(), set.words()), (2, &[1 << 3, 1 << 63][..]));
    set.insert_all(&[1 << 3 | 1 << 9, 0, 1]);
    assert_eq!(set, set_of(&[3, 9, 127]));
}

/// A set of one word, which holds no loop over its words, does as a wider one: it takes each place of its
/// word, the last among them, and none past it, joins and takes out the word beside its own and no word
/// past that, and is narrowed in place. Turned red by a one-word set that skips its word or reads past it.
#[test]
fn a_set_of_one_word_does_as_a_wider_one() {
    fn told<const WORDS: usize>() -> (Vec<usize>, [bool; 3], Vec<usize>, Vec<usize>, bool) {
        let places = |set: &LegPlaces<WORDS>| {
            let next = |at: &usize| set.next_from(at + 1);
            core::iter::successors(set.next_from(0), next).collect::<Vec<_>>()
        };
        let mut set = set_of::<WORDS>(&[0, 9, 63]);
        let put = [set.insert(9), set.contains(63), set.contains(10)];
        set.insert_all(&[1 << 4]);
        let all = places(&set);
        let less = set.less(&set_of(&[0, 63]));
        let left = places(&less);
        let one = set.narrow(true, |at| at > 4);
        assert_eq!((less.len(), less.is_empty()), (2, false));
        assert!(less.less(&less).is_empty());
        (all, put, left, places(&set), one)
    }
    let one = told::<1>();
    assert_eq!(one.0, [0, 4, 9, 63]);
    assert_eq!(one.1, [false, true, false]);
    assert_eq!(
        (one.2.as_slice(), one.3.as_slice()),
        (&[4, 9][..], &[9][..])
    );
    assert!(one.4, "the first place kept alone");
    assert_eq!(one, told::<2>());
    let mut set = set_of::<1>(&[63]);
    assert!(!set.insert(64) && !set.contains(64), "past its word");
    set.insert_all(&[0, 1]);
    assert_eq!(set, set_of(&[63]), "and a word past its own is none of it");
}

/// A set less another keeps the places the other does not hold, across the words, and counts its
/// places. CONTROL: the two sets share a place of each word. Turned red by a word left unread, or
/// by a place of the other alone counted or kept.
#[test]
fn a_column_less_another_keeps_the_places_the_other_does_not_owe_at() {
    let planned = set_of::<2>(&[0, 3, 64, 70]);
    let took = set_of(&[3, 70, 100]);
    assert_eq!(planned.less(&took), set_of(&[0, 64]));
    assert_eq!(planned.len(), 4);
    assert_eq!(planned.less(&planned).len(), 0);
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

/// The column takes back a leg that went out to nobody by the face's own bit, a group's whole count
/// with it. Turned red by a take-back that leaves the group's count.
#[test]
fn the_column_takes_back_a_leg_by_its_bit() {
    let mut owed = OwedLegs::<1, 2>::NONE;
    assert_eq!(owed.owe(4, LegOwes::Members(3)), Some(3));
    assert_eq!(owed.owe(9, LegOwes::Members(2)), Some(2));
    assert_eq!(owed.owe(1, LegOwes::Final), Some(1));
    owed.take_links(&[1 << 4 | 1 << 1]);
    assert_eq!(owed.group_finals(4), 0, "the group's whole count");
    assert_eq!(owed.group_finals(9), 2, "CONTROL: a group not taken back");
    assert_eq!(owed.words(), [1 << 9]);
    owed.take_links(&[1 << 9]);
    assert!(owed.is_empty());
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

/// The notes of an issue are folded into what the get owes once: of the planned legs, the row
/// gives back each whose link did not take the request, whether passed over or refused, and each
/// whose link's gate answered it at once; only a refused one is the get's refusal. Turned red by a
/// fold that keeps a gate's answered leg owed (`LegNotes::given_back` reading `Lost` alone),
/// which leaves the get waiting on a Final no peer sends, or that gives back a leg its link took.
#[test]
fn a_gets_notes_fold_once_into_what_it_owes() {
    let planned = set_of(&[1, 2, 3, 70]);
    let notes = LegNotes::<2>::NONE;
    assert!(!notes.any() && notes.given_back(&planned) == LegPlaces::NONE);
    assert_eq!(
        notes.taken(&planned),
        planned,
        "CONTROL: an issue every link took gives no leg back"
    );
    // 1 had no room at first and then took it; 2 took it and its gate answered; 3 ended under the
    // send; 70 refused it.
    assert!(!LegNotes::<2>::unasked(&[0]).any(), "no place named");
    let mut notes = LegNotes::<2>::unasked(&[1 << 1]);
    assert!(notes.any());
    assert!(notes.given_back(&planned).contains(1), "not taken so far");
    notes.took(1);
    notes.note(LegNote::Answered, 2);
    notes.note(LegNote::Ended, 3);
    notes.note(LegNote::Refused, 70);
    notes.note(LegNote::Refused, 200);
    assert!(notes.any());
    let taken = notes.taken(&planned);
    assert!(taken.contains(1) && taken.contains(2) && taken.len() == 2);
    let back = notes.given_back(&planned);
    assert!(!back.contains(1), "a leg its link took stays owed");
    assert!(
        back.contains(2) && back.contains(3) && back.contains(70),
        "answered, passed over and refused legs are given back"
    );
    let refused = back.less(&notes.passed());
    assert_eq!(refused.len(), 1, "only the refusal is the get's");
    assert!(refused.contains(70));
    assert_eq!(
        [1, 2, 3, 70, 200].map(|at| notes.noted(at)),
        [
            None,
            Some(LegNote::Answered),
            Some(LegNote::Ended),
            Some(LegNote::Refused),
            None,
        ],
        "a place past the table is noted nowhere"
    );
}

/// A face has the last note alone, whatever its earlier sends came to, and each note says what the
/// issue reads of it: whether the leg goes back to the get's row, whether that is a refusal of the
/// get's, whether its link has no room for the request, and whether it leaves the view. The CONTROL
/// is the face whose link took the request since. Turned red by a note that keeps a bit of the one
/// before, or by a link with no room that leaves the view.
#[test]
fn a_faces_last_note_says_what_became_of_its_leg() {
    // The place of a face in the second word.
    const AT: usize = 65;
    let mut planned = LegPlaces::<2>::NONE;
    let _ = planned.insert(AT);
    let each = [
        (LegNote::Full, [true, true, true, false]),
        (LegNote::Refused, [true, true, false, true]),
        (LegNote::Left, [true, true, false, false]),
        (LegNote::Ended, [true, false, false, true]),
        (LegNote::Passed, [true, false, false, false]),
        (LegNote::Answered, [true, false, false, false]),
    ];
    for (before, _) in each {
        for (note, says) in each {
            let mut notes = LegNotes::<2>::NONE;
            notes.note(before, AT);
            notes.note(note, AT);
            assert_eq!(notes.noted(AT), Some(note), "{note:?} after {before:?}");
            let back = notes.given_back(&planned);
            let read = [
                back.contains(AT),
                back.less(&notes.passed()).contains(AT),
                notes.full().contains(AT),
                notes.leaves_view(AT),
            ];
            assert_eq!(read, says, "{note:?} after {before:?}");
            assert_eq!(
                notes.taken(&planned).is_empty(),
                note != LegNote::Answered,
                "{note:?}: a leg its gate answered went out"
            );
            notes.took(AT);
            assert_eq!(notes.noted(AT), None, "CONTROL: taken after {note:?}");
            assert!(notes.given_back(&planned).is_empty(), "CONTROL: {note:?}");
        }
    }
}

/// A set names several places where two of its bits are set, in one word or in two, and not where
/// one is or none, whichever word holds it. Turned red by a reading of the first word alone.
#[test]
fn a_column_names_several_places_from_its_second_on() {
    fn several<const WORDS: usize>(places: &[usize]) -> bool {
        set_of::<WORDS>(places).names_several()
    }
    for (places, expected) in [
        (&[][..], false),
        (&[0], false),
        (&[63], false),
        (&[3, 9], true),
    ] {
        assert_eq!(several::<1>(places), expected, "{places:?}");
        assert_eq!(several::<2>(places), expected, "{places:?} of two words");
    }
    assert!(!several::<2>(&[64]));
    assert!(several::<2>(&[63, 64]));
}

/// The places a set names are narrowed where they lie: to every one the caller keeps, or to the
/// first of them alone, and where that one is asked for and none is kept the set stands as it was.
/// The places lie in two words. Turned red by a choice that leaves a place beside the one chosen, or
/// by one that empties a set it chose nothing of.
#[test]
fn a_set_is_narrowed_to_the_places_kept_or_to_the_first_alone() {
    let all = set_of::<2>(&[1, 5, 63, 64, 90]);
    for (first, kept, chosen, left) in [
        (false, &[5, 64][..], false, &[5, 64][..]),
        (false, &[], false, &[]),
        (true, &[64, 90], true, &[64]),
        (true, &[1], true, &[1]),
        (true, &[], false, &[1, 5, 63, 64, 90]),
    ] {
        let mut set = all;
        assert_eq!(set.narrow(first, |at| kept.contains(&at)), chosen);
        assert!(
            core::iter::successors(set.next_from(0), |at| set.next_from(at + 1))
                .eq(left.iter().copied()),
            "first {first}, kept {kept:?}: {:?}",
            set.words()
        );
    }
}

/// Which members of a group owe is kept in the words the groups' debts leave, by the members' rows: all
/// of them for one group, and an even share for each of more, the debts of the rows that still have a bit
/// kept as another group is asked. A row past them is told apart from none, as is each of a column whose
/// words the debts fill, and a word a debt that ended leaves is taken with no member owing. Turned red by
/// a share that covers a debt or another group's bits (`bits_at`), or by bits left where they lay as the
/// shares narrow (`hold_group`).
#[cfg(feature = "session-multicast")]
#[test]
fn the_members_that_owe_are_kept_beside_the_debts() {
    type Column = OwedLegs<1, 8>;
    /// The tag of the member of row `row`.
    fn tag(row: u64) -> u64 {
        row + 1
    }
    /// The rows of the group at `at` told apart, and those of them that owe.
    fn told(owed: &Column, at: usize) -> (u64, Vec<u64>) {
        let rows = (0..).take_while(|row| owed.member_owes(at, tag(*row)).is_some());
        let rows = rows.count() as u64;
        let owing = (0..rows).filter(|row| owed.member_owes(at, tag(*row)) == Some(true));
        (rows, owing.collect())
    }
    let mut owed = Column::NONE;
    assert_eq!(told(&owed, 3), (0, Vec::new()), "asked of no group");
    assert_eq!(owed.member_owes(3, 0), None, "a link's peer");
    // The groups asked so far, each owing at every seventh row of those it has a bit for.
    let shares = [224, 96, 32, 32, 0];
    for (groups, rows) in shares.into_iter().enumerate() {
        let at = 10 * (groups + 1);
        assert_eq!(owed.owe(at, LegOwes::Members(9)), Some(9));
        assert_eq!(told(&owed, at), (rows, Vec::new()), "group {groups}");
        for row in (groups as u64..rows).step_by(7) {
            assert_eq!(owed.set_member(at, tag(row), true), Some(false));
        }
        assert_eq!(owed.set_member(at, tag(rows), true), None, "past the bits");
        for group in 0..=groups {
            let at = 10 * (group + 1);
            let owing = (group as u64..rows).step_by(7).collect();
            assert_eq!(told(&owed, at), (rows, owing), "group {group} of {groups}");
            assert_eq!(owed.group_finals(at), 9, "no Final is counted by it");
        }
    }
    let mut owed = Column::NONE;
    for at in [1, 2] {
        assert_eq!(owed.owe(at, LegOwes::Members(1)), Some(1));
        assert_eq!(owed.set_member(at, tag(5), true), Some(false));
    }
    assert!(owed.end(1, true));
    assert_eq!(owed.owe(3, LegOwes::Members(1)), Some(1));
    assert_eq!(
        told(&owed, 3),
        (96, Vec::new()),
        "in the place of the first"
    );
    assert_eq!(told(&owed, 2), (96, [5].into()), "beside it");
    assert_eq!(owed.set_member(2, tag(5), false), Some(true));
    assert_eq!(told(&owed, 2), (96, Vec::new()));
}

/// What is lost of each member of a group is kept apart where every member asked stands in the first half
/// of the rows told apart: no other member's reply takes it, one that came later owes nothing as before,
/// and a member past the rows is told apart from none still. Where one that was asked stands in the other
/// half nothing is kept apart, and that one owes as before. Turned red by a mark that lies over a member's
/// own bit (`MARK_SHIFT`), by a member past the bits taken for one that came later (`is_past_marks`), or by
/// marks begun over a member that owes (`LegColumn::mark_losses`).
#[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
#[test]
fn what_is_lost_of_each_member_is_kept_apart_in_the_first_half_of_the_rows() {
    /// The group's place, and the tag of the member of row `row`.
    const AT: usize = 3;
    fn tag(row: u64) -> u64 {
        row + 1
    }
    let asked = |rows: &[u64]| {
        let mut owed = OwedLegs::<1, 2>::NONE;
        assert_eq!(owed.owe(AT, LegOwes::Members(4)), Some(4));
        for row in rows {
            let _ = owed.set_member(AT, tag(*row), true);
        }
        owed.mark_losses(AT);
        owed
    };
    let mut owed = asked(&[0, 7, 15, 40]);
    assert!(!owed.lost_some(), "CONTROL");
    assert!(owed.lose_of(AT, tag(7)));
    assert!(owed.lost_some());
    for (row, owes) in [
        (0, Some(true)),
        (1, Some(false)),
        (7, Some(true)),
        (15, Some(true)),
        (23, Some(false)),
        (40, None),
        (48, None),
    ] {
        assert_eq!(owed.member_owes(AT, tag(row)), owes, "row {row}");
    }
    assert!(!owed.take_loss_of(AT, tag(0)), "another's");
    assert!(!owed.lose_of(AT, tag(23)), "it was asked nothing");
    assert!(!owed.lose_of(AT, tag(40)), "no mark is kept of it");
    assert!(!owed.lose_of(AT, 0), "a link's peer");
    assert_eq!(owed.set_member(AT, tag(7), false), Some(true), "its Final");
    assert!(owed.take_loss_of(AT, tag(7)), "its Final took nothing back");
    assert!(!owed.take_loss_of(AT, tag(7)), "once");
    assert!(!owed.lost_some());
    assert_eq!(owed.group_finals(AT), 4, "no Final is counted by it");
    // One of a row past the marks owes the get once none are kept.
    assert!(owed.lose_of(AT, tag(0)));
    assert_eq!(owed.set_member(AT, tag(23), true), Some(false));
    assert_eq!(owed.member_owes(AT, tag(23)), Some(false), "CONTROL");
    assert_eq!(owed.end_marks(AT), Some(true), "something was lost");
    assert_eq!(owed.end_marks(AT), None, "none is kept");
    assert!(!owed.lost_some());
    assert_eq!(asked(&[0]).end_marks(AT), Some(false));
    assert_eq!(owed.set_member(AT, tag(23), true), Some(false));
    assert_eq!(owed.member_owes(AT, tag(23)), Some(true));
    assert!(!owed.lose_of(AT, tag(0)));
    // And where one was asked from the start.
    let mut owed = asked(&[0, 16]);
    assert!(!owed.lose_of(AT, tag(0)));
    assert_eq!(owed.member_owes(AT, tag(16)), Some(true));
    assert_eq!(owed.member_owes(AT, tag(17)), Some(false));
}

/// A group of more members than its count of Finals holds is refused, with nothing changed. Turned red by
/// a count that spills into the mark above it (`GroupDebt::MARKS`).
#[test]
fn a_group_of_more_members_than_are_counted_is_refused() {
    const MOST: u16 = 0x7fff;
    let mut owed = OwedLegs::<1, 2>::NONE;
    assert_eq!(owed.owe(3, LegOwes::Members(MOST + 1)), None);
    assert!(owed.is_empty());
    assert_eq!(owed.owe(3, LegOwes::Members(MOST)), Some(MOST));
    assert_eq!(owed.group_finals(3), MOST);
}

/// A member that owes a get its Final and came again is noted for its group alone, to the end of that
/// group's debt: its count, its place and who owes it stay, and a debt that takes the word after it holds
/// no such note. One that owes nothing, a link's peer and a group not asked note none. Turned red by a
/// note read as part of the place (`GroupDebt::place`), or by one a debt after it keeps (`hold_group`).
#[cfg(feature = "session-multicast")]
#[test]
fn a_member_that_came_again_is_noted_for_its_group_alone() {
    let mut owed = OwedLegs::<1, 8>::NONE;
    for at in [1, 2] {
        assert_eq!(owed.owe(at, LegOwes::Members(2)), Some(2));
        assert_eq!(owed.set_member(at, 5, true), Some(false));
    }
    assert!(!owed.came_again(1, 6), "a member that owes nothing");
    assert!(!owed.came_again(1, 0), "a link's peer");
    assert!(!owed.came_again(3, 5), "a group not asked");
    assert!(!owed.asks_again(1) && !owed.asks_again(3));
    assert!(owed.came_again(1, 5));
    assert!(owed.asks_again(1) && !owed.asks_again(2));
    assert_eq!((owed.group_finals(1), owed.group_finals(2)), (2, 2));
    assert_eq!(owed.member_owes(1, 5), Some(true));
    assert!(owed.at_most(1, 1) && owed.asks_again(1), "one of them left");
    assert!(owed.end(1, false) && !owed.owes(1));
    assert!(!owed.asks_again(1), "it owes no more");
    assert_eq!(owed.owe(4, LegOwes::Members(1)), Some(1));
    assert!(!owed.asks_again(4), "in the place of the first");
}

/// A group's place no word names is refused, and one the column has no word for, with nothing changed.
/// Turned red by a place that spills into the mark of the debt behind it (`GroupDebt::of`).
#[test]
fn a_groups_place_past_a_words_is_refused() {
    let mut owed = OwedLegs::<513, 2>::NONE;
    const LAST: usize = 0x3ffe;
    assert_eq!(owed.owe(LAST + 1, LegOwes::Members(1)), None);
    assert!(owed.is_empty());
    assert_eq!(owed.owe(LAST, LegOwes::Members(1)), Some(1));
    assert_eq!(owed.owe(3, LegOwes::Members(2)), Some(2));
    assert_eq!((owed.group_finals(LAST), owed.group_finals(3)), (1, 2));
}
