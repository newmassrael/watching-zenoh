// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::FaceRow;
use crate::bounded::Region;
use crate::limits::SessionLimits;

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

/// A row whose set columns are written over zero bytes is whole: empty peer's tables and nothing
/// to retract; given back, it has nothing to retract again. Turned red by set columns written
/// with a retraction owed, or by a give-back that keeps one.
#[test]
fn a_row_is_whole_once_its_set_is_written() {
    let block = Zeroed::<FaceRow<Region>>::new();
    // SAFETY: the block holds all zero bytes, aligned for a row, and is reached by this test
    // alone; the row is referenced only once its set columns are written.
    let row = unsafe {
        FaceRow::write_set_over_zero(block.at, &SessionLimits::BUILD);
        &mut *block.at
    };
    assert!(!row.retracting, "a new row owes no retraction");
    assert_eq!(row.peer.subscribers.alias_count(&row.peer.keys), 0);
    row.retracting = true;
    row.give_back();
    assert!(!row.retracting, "a row given back owes no retraction");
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
    // SAFETY: as above; the row is whole with its set columns written.
    unsafe { core::ptr::drop_in_place(block.at) };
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
        let rows = PeerRows { finals };
        // SAFETY: the block is aligned for a row and reached by this test alone; the row is
        // referenced only once its set columns are written.
        let row = unsafe {
            FaceRow::count_set_at(block.at, BudgetKeys::default(), rows, &SessionLimits::BUILD);
            &*block.at
        };
        assert_eq!(row.peer.finals.has_room(), finals > 0, "{finals} Finals");
        assert!(!row.retracting);
        // SAFETY: the row was made whole above and is dropped once, in place.
        unsafe { core::ptr::drop_in_place(block.at) };
    }
}
