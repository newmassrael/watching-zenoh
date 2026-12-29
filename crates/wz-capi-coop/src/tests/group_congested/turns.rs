// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A droppable put behind a blocking put that waits for the full group's room, in a build where one
//! waits for its turn on a held send place (`Session::place_in_turn`): a group's send waits for its
//! socket with the place held, where a link's lets go of it. The orders of the two threads, searched
//! by the model checker (`wz_host_sync::model`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_host_sync::model::scope;
use wz_host_sync::Parker;

use super::super::sim::every_schedule;
use super::*;

/// A put of a datagram of its own on the group of `member`, whose clock no test thread reads.
fn put(member: &MemberEngine, congestion: CongestionControl) -> Result<usize, FanoutError> {
    member.publish_on_wire_all(
        "demo/group/turn",
        &WireKey::literal(),
        &PAYLOAD,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    )
}

/// A member of `sim` whose socket is full for `full_us`, with a frame held for it.
fn full_member(sim: &Sim, full_us: u64) -> EngineHold<MemberEngine> {
    let member = hold_member_of(sim);
    sim.fill_group_for(GROUP_AT, full_us);
    put_with(sim, &member, CongestionControl::Drop);
    member
}

/// The droppable put's wait for its turn ends at its own wait before a drop, the blocking put
/// still waiting, and its caller is told; the blocking put waits its whole wait. Turned red by
/// a wait for the place that no time bounds, which leaves the two threads waiting for each
/// other, or by a droppable put that is told nothing.
#[test]
fn a_droppable_put_behind_a_put_that_waits_for_the_groups_room_ends_at_its_own_wait() {
    every_schedule(|sim| {
        let member = full_member(sim, u64::MAX);
        let (held, answered) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
        sim.beside_withheld_room({
            let (held, answered) = (Arc::clone(&held), Arc::clone(&answered));
            move || {
                held.unpark();
                answered.park();
            }
        });
        scope(|threads| {
            let behind = threads.spawn(|| {
                held.park();
                let told = put(&member, CongestionControl::Drop);
                answered.unpark();
                told
            });
            let waited = dropped_with(sim, &member, CongestionControl::Block);
            assert_eq!(behind.join(), Err(FanoutError::HeldConduit), "told a drop");
            assert_eq!(waited, CLOSE_WAIT, "the blocking put's own wait");
        });
        SessionDrive::close(&*member);
    });
}

/// The droppable put is sent once the blocking put before it had its room and let go of the
/// place. CONTROL: a schedule in which it found the place held. Turned red by a droppable put
/// dropped at a held place.
#[test]
fn a_droppable_put_behind_a_put_the_groups_room_comes_for_is_sent() {
    let held_at = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&held_at);
    every_schedule(move |sim| {
        let member = full_member(sim, FULL_FOR);
        let sent = sim.sent_to_group(GROUP_AT);
        let held = Arc::new(Parker::new());
        sim.beside_withheld_room({
            let (held, clock) = (Arc::clone(&held), sim.clock());
            move || {
                held.unpark();
                clock.advance_ms(FULL_FOR.div_ceil(1_000));
            }
        });
        scope(|threads| {
            let behind = threads.spawn(|| {
                held.park();
                put(&member, CongestionControl::Drop)
            });
            assert_eq!(
                put(&member, CongestionControl::Block),
                Ok(0),
                "had its room"
            );
            assert_eq!(behind.join(), Ok(0), "its turn came");
        });
        seen.fetch_add(
            member.takes.puts_found_held.load(Ordering::SeqCst),
            Ordering::SeqCst,
        );
        assert_eq!(
            sim.sent_to_group(GROUP_AT),
            sent + 3,
            "the held frame and both puts"
        );
        SessionDrive::close(&*member);
    });
    assert!(
        held_at.load(Ordering::SeqCst) > 0,
        "CONTROL: a schedule in which the put found the place held"
    );
}
