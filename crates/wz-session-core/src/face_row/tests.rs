// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::FaceRow;
use crate::bounded::Region;
use crate::limits::SessionLimits;
use crate::link_life::{LinkPhase, LinkRole, LinkTimes};
use crate::peer_tables::PeerTables;
use crate::reply_stage::FinalStaging;

/// The times a test's row counts its life in: none of them is reached, as nothing steps the life.
const TIMES: LinkTimes = LinkTimes {
    open_timeout_ms: 1_000,
    redial_ms: None,
    dial_look_ms: 10,
    accept_timeout_ms: 1_000,
    open_retry: crate::link_life::OpenRetry::Once,
};

/// A block of all zero bytes for one row of `T`, given back when dropped; the row it holds, if
/// made whole, is dropped by the test that made it.
struct Zeroed<T> {
    at: *mut T,
    layout: std::alloc::Layout,
}

impl<T> Zeroed<T> {
    fn new() -> Self {
        let layout = std::alloc::Layout::new::<T>();
        // SAFETY: a row is a type of some bytes.
        let at = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<T>();
        assert!(!at.is_null(), "the test allocator answers");
        Self { at, layout }
    }
}

impl<T> Drop for Zeroed<T> {
    fn drop(&mut self) {
        // SAFETY: the block was given with this layout and is given back once.
        unsafe { std::alloc::dealloc(self.at.cast::<u8>(), self.layout) };
    }
}

/// A row whose set columns are written over zero bytes and whose face is written after is whole:
/// its number, an `Idle` life of the role it was made for, empty peer's tables and nothing to
/// retract; given back, it has nothing to retract again. Turned red by a `write_face` that leaves
/// the number or the life unwritten, by set columns written with a retraction owed, or by a
/// give-back that keeps one.
#[test]
fn a_row_is_whole_once_its_set_and_its_face_are_written() {
    let block = Zeroed::<FaceRow<Region>>::new();
    // SAFETY: the block holds all zero bytes, aligned for a row, and is reached by this test
    // alone; the set columns are written before the face, and the row is referenced only after.
    let row = unsafe {
        FaceRow::write_set_over_zero(block.at, &SessionLimits::BUILD);
        FaceRow::<Region>::write_face(block.at, 7, TIMES, LinkRole::Taken, 0);
        &mut *block.at
    };
    assert_eq!(row.id, 7);
    assert_eq!(row.life.phase(), LinkPhase::Idle);
    assert_eq!(row.life.role(), LinkRole::Taken);
    assert!(!row.retracting, "a new row owes no retraction");
    assert_eq!(row.peer.subscribers.alias_count(), 0);
    assert_eq!(row.peer.finals.owed(), 0);
    row.retracting = true;
    row.give_back();
    assert!(!row.retracting, "a row given back owes no retraction");
    assert_eq!(row.id, 7, "CONTROL: the give-back leaves the face's number");
    // SAFETY: the row was made whole above and is dropped once, in place.
    unsafe { core::ptr::drop_in_place(block.at) };
}

/// A new row chains no leg, and a row given back chains none, whatever its face held: the legs of a
/// face that departs are let go of by the session's relations, and its row keeps no head into them.
/// Turned red by set columns that leave the heads unwritten, or a give-back that keeps them.
#[test]
fn a_row_given_back_chains_no_leg() {
    use crate::get_legs::{GetLegs, LegChain};
    let block = Zeroed::<FaceRow<Region, (), LegChain>>::new();
    // SAFETY: as above.
    let row = unsafe {
        FaceRow::write_set_over_zero(block.at, &SessionLimits::BUILD);
        FaceRow::<Region, (), LegChain>::write_face(block.at, 2, TIMES, LinkRole::Taken, 0);
        &mut *block.at
    };
    assert!(row.legs.is_empty(), "a new row chains no leg");
    let mut legs = GetLegs::<u64, u8>::default();
    assert!(legs.hold(&mut row.legs, 2, crate::wire_id::request_id_at(1, 0), 9));
    assert!(
        !row.legs.is_empty(),
        "CONTROL: the leg is chained to the row"
    );
    row.give_back();
    assert!(row.legs.is_empty(), "a row given back chains no leg");
    // SAFETY: the row was made whole above and is dropped once, in place.
    unsafe { core::ptr::drop_in_place(block.at) };
}

/// The peer's tables of a row are reached through its place before its face is written, and a
/// quota stated there holds once the row is whole. Turned red by a `write_set_over_zero` that does
/// not hold the peer's tables to the session's limits.
#[test]
fn a_rows_peer_is_held_to_the_limits_before_its_face_is_written() {
    use crate::limit_binding::Quota;
    let mut limits = SessionLimits::BUILD;
    if limits
        .select_max_peer_keyexpr_aliases(Quota::at_most(2))
        .is_err()
    {
        // A build whose limits keep the build's value alone states no other quota.
        return;
    }
    let block = Zeroed::<FaceRow<Region>>::new();
    // SAFETY: as above; the peer's tables are read through the row's place before it is whole.
    let quota = unsafe {
        FaceRow::write_set_over_zero(block.at, &limits);
        FaceRow::<Region>::peer_at(block.at)
            .subscribers
            .alias_quota()
            .get()
    };
    assert_eq!(quota, Quota::at_most(2));
    // SAFETY: as above.
    unsafe {
        FaceRow::<Region>::write_face(block.at, 1, TIMES, LinkRole::Dial, 1);
        core::ptr::drop_in_place(block.at);
    }
}

/// A row's description is its peer's tables' lines at the peer's offset in the row and, where the
/// session answers queries, one line more: the Finals', over the rows it is handed. Turned red by
/// a description that reads the peer at the row's start, or adds the Finals' line where it is
/// asked for none.
#[test]
fn a_rows_description_adds_the_finals_line_only_where_asked() {
    const AT: usize = 64;
    let peer = AT + core::mem::offset_of!(FaceRow<Region>, peer);
    let without = FaceRow::<Region>::places(AT, 4096, None);
    let with = FaceRow::<Region>::places(AT, 4096, Some(8192));
    let alone = PeerTables::<Region>::places(peer, 4096);
    assert_eq!(without.seq_lines().len(), alone.seq_lines().len());
    assert_eq!(with.seq_lines().len(), alone.seq_lines().len() + 1);
    let finals = &with.seq_lines()[alone.seq_lines().len()];
    let expected = PeerTables::<Region>::finals_place(peer, 8192);
    assert_eq!((finals.seq, finals.rows), (expected.seq, expected.rows));
    for (line, peer_line) in without.seq_lines().iter().zip(alone.seq_lines()) {
        assert_eq!(line.seq, peer_line.seq, "the peer's lines at its offset");
    }
}

/// A row counted on use is counted the rows it is handed: a Final for each it may owe, none where
/// it is handed none. Turned red by a `count_set_at` that leaves the peer's tables uncounted.
#[cfg(feature = "alloc")]
#[test]
fn a_row_counted_on_use_holds_the_rows_it_is_counted() {
    use crate::bounded::OnUse;
    use crate::on_use::BudgetKeys;
    use crate::peer_tables::PeerRows;
    for finals in [0, 1] {
        let block = Zeroed::<FaceRow<OnUse>>::new();
        let rows = PeerRows {
            finals,
            ..PeerRows::default()
        };
        // SAFETY: the block is aligned for a row and reached by this test alone; the set columns
        // are written before the face, and the row is referenced only after.
        let row = unsafe {
            FaceRow::count_set_at(block.at, BudgetKeys::default(), rows, &SessionLimits::BUILD);
            FaceRow::<OnUse>::write_face(block.at, 3, TIMES, LinkRole::Taken, 0);
            &*block.at
        };
        assert_eq!(row.peer.finals.has_room(), finals > 0, "{finals} Finals");
        assert!(!row.retracting);
        // SAFETY: the row was made whole above and is dropped once, in place.
        unsafe { core::ptr::drop_in_place(block.at) };
    }
}
