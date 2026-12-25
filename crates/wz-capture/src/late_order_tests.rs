// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A MESSAGE THAT BECOMES READABLE LATE IS WORK FOR WHAT FOLLOWED IT, AND NOT
//! FOR THE CAPTURE BEFORE IT.
//!
//! A stream's message is read when its last byte arrives, and one behind a lost
//! segment when the wait for that segment is given up. It stands in capture
//! order at the packet of its first byte, so by then the messages of other flows
//! that followed that packet have been read and folded: every reading kept
//! between calls has to take it before them.
//!
//! Each reading is held to the document of one that begins again, and its work
//! to the same number of messages behind a short capture and a long one.

use alloc::vec::Vec;

use crate::datagram_tests::{frame_carrying, push, sender_space};
use crate::e2e_selector_tests::declarations as e2e_rules;
use crate::list_moves_tests::{Capture, Readings, SESSION};
use crate::payload::formats::FormatMap;
use crate::segment_row_tests::declarations as segment_rules;
use crate::selection_since_tests::{framed, Reconnecting};
use crate::transfer_rule_tests::declarations as transfer_rules;

/// What keeps a stream's message from being read when its first byte arrives.
#[derive(Clone, Copy, Debug)]
enum Kept {
    /// A segment before it was lost, so it is read when the wait is over.
    BehindALoss,
    /// It is as long as many packets, and a call falls between them.
    ByItsLength,
}

/// Steps of one capture: how many are asked, and how many messages each flow
/// sends in one.
const STEPS: usize = 40;
const A_STEP: usize = 4;
/// Packets a long message takes: no multiple of a step, so that most steps end
/// inside one.
const PARTS: usize = 7;

fn put(value: u8, len: usize) -> Vec<u8> {
    frame_carrying(&push(
        sender_space(0, Some("demo/temp")),
        &alloc::vec![value; len],
    ))
}

/// The most messages each reading folds in one step, over a capture that held
/// `before` messages when its stream began.
fn most_folded_in_a_step(before: usize, kept: Kept) -> Vec<(&'static str, u64)> {
    let text = alloc::format!("{}{}\n{}", e2e_rules(), transfer_rules(), segment_rules(""));
    let mut map = FormatMap::new();
    map.declare_all(&text).expect("declarations install");
    let mut c = Capture::opening();
    for n in 0..before {
        c.put(SESSION, "demo/temp", &[n as u8; 4]);
    }
    for (from_low, message) in Reconnecting::connection(0) {
        let packet = c.wire.packet(0, from_low, &message);
        c.raw(packet);
    }
    let (mut ours, mut again) = (Readings::new(), Readings::new());
    c.numbering.drain(&c.d);
    let _ = ours.documents(&c, (&map, &text), 0);
    let _ = again.documents(&c, (&map, &text), 0);
    let mut cursor = c.numbering.issued;
    let mut most: Vec<(&'static str, u64)> =
        ours.work().iter().map(|(name, _, _)| (*name, 0)).collect();
    for step in 0..STEPS {
        for n in 0..A_STEP {
            let packet = match kept {
                Kept::BehindALoss => c.wire.packet(0, true, &put(n as u8, 4)),
                Kept::ByItsLength => {
                    let at = step * A_STEP + n;
                    let whole = framed(&put((at / PARTS) as u8, 700));
                    let cut = whole.len().div_ceil(PARTS);
                    let part = whole.chunks(cut).nth(at % PARTS).expect("a part");
                    c.wire.segment(0, true, part)
                }
            };
            // The first segment of the second step is the one that is lost.
            if !(matches!(kept, Kept::BehindALoss) && (step, n) == (1, 0)) {
                c.raw(packet);
            }
            c.put(SESSION, "demo/temp", &[n as u8; 4]);
        }
        c.numbering.drain(&c.d);
        let was = ours.work();
        again.begin_again();
        let mine = ours.documents(&c, (&map, &text), cursor);
        let theirs = again.documents(&c, (&map, &text), cursor);
        for ((name, mine), (_, theirs)) in mine.iter().zip(&theirs) {
            assert_eq!(mine, theirs, "{kept:?}, step {step}: {name}");
        }
        for ((most, was), now) in most.iter_mut().zip(&was).zip(&ours.work()) {
            most.1 = most.1.max(now.2 - was.2);
        }
        cursor = c.numbering.issued;
    }
    most
}

#[test]
fn a_message_read_late_is_folded_with_what_followed_it_and_no_more() {
    for kept in [Kept::BehindALoss, Kept::ByItsLength] {
        assert_eq!(
            most_folded_in_a_step(100, kept),
            most_folded_in_a_step(800, kept),
            "{kept:?}"
        );
    }
}
