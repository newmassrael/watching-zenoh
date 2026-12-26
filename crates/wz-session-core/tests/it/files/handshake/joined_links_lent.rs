// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A frame a batch keeps open in the slot its link lent, where the session has two links: the slot
//! goes back to the link that lent it whatever becomes of the frame, and the frame leaves by the
//! link its priority is chosen by when the batch ends.

use std::sync::atomic::Ordering;

use super::joined_links::{TwoLinks, LATER, URGENT};
use wz_session_core::link::LinkKind;
use wz_session_core::qos::Priority;

/// Two lending links, the first of the urgent band, and an urgent frame open in its slot.
fn an_open_frame() -> TwoLinks {
    let links = TwoLinks::over([LinkKind::Tcp; 2], true);
    links.bands(URGENT, LATER);
    links.session.batch_start().expect("a batch starts");
    links.put(true, Priority::RealTime);
    assert_eq!(
        [links.first.outstanding(), links.second.outstanding()],
        [1, 0],
        "CONTROL: the frame is open in a slot of its link"
    );
    assert_eq!(links.frames(), [0, 0]);
    links
}

/// Nothing lent is left: every slot was sent or given back.
fn holds_nothing(links: &TwoLinks) {
    assert_eq!(
        [links.first.outstanding(), links.second.outstanding()],
        [0, 0]
    );
}

/// A frame whose link stays its priority's leaves as the slot it was written in. Turned red by a
/// batch that copies a frame its link can send where it lies.
#[test]
fn an_open_frame_leaves_as_the_slot_of_its_link() {
    let links = an_open_frame();
    links.session.batch_stop().expect("the batch ends");
    assert_eq!(links.frames(), [1, 0]);
    assert_eq!(links.first.by_slot.load(Ordering::SeqCst), 1);
    holds_nothing(&links);
    assert_eq!(links.session.batch_lend_counts().slot_frames, 1);
}

/// A frame whose priority moved to the other link while it was open leaves by that one, as bytes,
/// and its slot goes back to the link that lent it. Turned red by a frame sent by the link whose
/// slot it lies in, whichever link its priority is chosen by.
#[test]
fn an_open_frame_whose_priority_moved_leaves_by_the_other_link() {
    let links = an_open_frame();
    links.bands(LATER, URGENT);
    links.session.batch_stop().expect("the batch ends");
    assert_eq!(links.frames(), [0, 1]);
    assert_eq!(links.first.aborted.load(Ordering::SeqCst), 1);
    assert_eq!(links.second.by_slot.load(Ordering::SeqCst), 0, "as bytes");
    holds_nothing(&links);
    assert_eq!(links.session.batch_lend_counts().moved_to_heap, 1);
}

/// A frame that moved to a link which begins no frame yet is kept for it and not lost: neither link
/// is handed it, and it leaves once the link can begin it. Turned red by a moved frame handed over
/// whether or not the link can begin it.
#[test]
fn a_moved_frame_is_kept_for_a_link_that_begins_none_yet() {
    let links = an_open_frame();
    links.bands(LATER, URGENT);
    links.second.busy.store(true, Ordering::SeqCst);
    links.session.batch_stop().expect("the batch ends");
    assert_eq!(links.frames(), [0, 0], "kept");
    holds_nothing(&links);
    links.second.busy.store(false, Ordering::SeqCst);
    links.session.offer_kept();
    assert_eq!(links.frames(), [0, 1]);
}

/// A link that leaves the session takes its slot back at once and none of the frame, which leaves
/// by the link that stays. Turned red by a link that goes with the frame open in its slot.
#[test]
fn a_link_that_leaves_gives_up_the_frame_open_in_its_slot() {
    let links = an_open_frame();
    assert_eq!(links.session.del_link(&links.session.link), 1, "one stays");
    holds_nothing(&links);
    assert_eq!(links.first.aborted.load(Ordering::SeqCst), 1);
    links.session.batch_stop().expect("the batch ends");
    assert_eq!(links.frames(), [0, 1]);
    assert_eq!(links.second.by_slot.load(Ordering::SeqCst), 0, "as bytes");
    assert_eq!(links.session.batch_lend_counts().moved_to_heap, 1);
}
