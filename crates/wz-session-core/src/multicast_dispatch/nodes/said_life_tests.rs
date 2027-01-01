// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a JOIN says of its node's life is read under either rule a member's JOIN is judged by.

use super::super::tests::{frame_head, heard, running_with, sn0, SRC_A, ZID_A};
use super::*;
use crate::sn::RxAdmit;
use std::vec::Vec;

const LEASE_MS: u64 = 8_000;

/// The life the member stands in.
const LIFE: u32 = 7;

/// What a member that says it is in [`LIFE`], and said its frame 0 in it, has the session do as its next
/// JOIN says `life` and `changes` and states `next`, the JOINs judged by zenoh's rule where `zenoh`.
fn next_join(zenoh: bool, (life, changes): (u32, u32), next: u64) -> Vec<Duty> {
    let mut d = running_with::<2>(MulticastConfig::new(LEASE_MS).scoping_members());
    let says = |(number, changes), next, now_ms| {
        let baseline = JoinBaseline {
            next_sn_reliable: next,
            lease_ms: LEASE_MS,
            ..sn0()
        };
        HeardJoin {
            life: Some(SaidLife { number, changes }),
            ..heard(ZID_A, SRC_A, baseline, zenoh, now_ms)
        }
    };
    let met = d.meet_join(says((LIFE, 0), 0, 1_000), |_, _| {});
    assert_eq!(met.outcome, JoinOutcome::Admitted, "CONTROL");
    let first = d.admit_member_head(SRC_A, frame_head(true, 0), 1_000);
    assert_eq!(first.judged.verdict(), Some(RxAdmit::Accept), "CONTROL");
    let again = d.meet_join(says((life, changes), next, 2_000), |_, _| {});
    again.duties.duties.collect()
}

/// The lines of a member that begins anew at the address it had end with the JOIN that says so, and none
/// is sure any more behind a JOIN that counts a word no row heard. The CONTROL is the JOIN that says the
/// life held and what was heard of it, which has nothing done. So it is under either rule: which numbers a
/// member's JOIN seeds is the rule's, and what it says of its node's life is not. Turned red by a rule
/// under which a member's JOIN is not read for its life (`MulticastDispatcher::judges_join`).
#[test]
fn the_life_a_members_join_says_is_read_under_either_rule() {
    let mut unread = Vec::new();
    for zenoh in [false, true] {
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        if zenoh && !ZENOH_JOIN_RULE_BUILT {
            continue;
        }
        assert!(next_join(zenoh, (LIFE, 0), 1).is_empty(), "CONTROL {zenoh}");
        for (said, next, duty) in [
            ((LIFE + 1, 0), 0, Duty::EndLife),
            ((LIFE, 1), 1, Duty::LinesUnsure),
        ] {
            let duties = next_join(zenoh, said, next);
            if !duties.contains(&duty) {
                unread.push((zenoh, said, duties));
            }
        }
    }
    assert!(unread.is_empty(), "zenoh's rule, said, done: {unread:?}");
}
