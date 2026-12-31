// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A droppable put behind a blocking put that waits for the full group's room, in a build where one
//! waits for its turn on a held send place (`Session::place_in_turn`): the blocking put waits in the
//! group's line with nothing held, as a put on a link does, and the droppable one waits there behind
//! it. Where the line moves on under it, the orders of the two threads are searched by the model
//! checker (`wz_host_sync::model`).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_host_sync::model::scope;
use wz_host_sync::Parker;

use super::super::sim::every_schedule;
use super::*;

/// A member of `sim` whose socket is full for `full_us`, with a frame held for it, and whose waits
/// spend the world's clock.
fn full_member(sim: &Sim, full_us: u64) -> EngineHold<MemberEngine> {
    let member = hold_member_of(sim);
    sim.spend_idle_waits();
    sim.fill_group_for(GROUP_AT, full_us);
    put_with(sim, &member, CongestionControl::Drop);
    member
}

/// The droppable put, made while the blocking one waits, ends at its own wait before a drop and its
/// caller is told; the blocking put waits its whole wait. Turned red by a droppable put that waits as
/// long as the one ahead of it, or by one that is told nothing.
#[test]
fn a_droppable_put_behind_a_put_that_waits_for_the_groups_room_ends_at_its_own_wait() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let member = full_member(&sim, u64::MAX);
        let behind = Rc::new(Cell::new(None));
        sim.beside_idle_wait(|| true, {
            let (member, clock, behind) = (member.clone(), sim.clock(), Rc::clone(&behind));
            move || behind.set(Some(answer_on(&clock, &member, CongestionControl::Drop)))
        });
        let waited = dropped_with(&sim, &member, CongestionControl::Block);
        let (told, took) = behind.take().expect("CONTROL: put while the other waited");
        assert_eq!(told, Err(FanoutError::HeldConduit), "told a drop");
        assert!(
            (DROP_WAIT..DROP_WAIT + LOOKS).contains(&took),
            "the droppable put's own wait: {took} us"
        );
        assert!(
            (CLOSE_WAIT..CLOSE_WAIT + LOOKS).contains(&waited),
            "the blocking put's own wait: {waited} us"
        );
        SessionDrive::close(&*member);
    });
}

/// The droppable put is sent once the blocking put before it had its room and left the group's line,
/// but in a schedule that runs the looks of the other for as long as this one may wait, which ends
/// it at its own wait and no sooner. CONTROL: a schedule in which it found that put ahead of it and was
/// sent. Turned red by a droppable put dropped behind another's wait, or by one that is not sent once
/// the line moved.
#[test]
fn a_droppable_put_behind_a_put_the_groups_room_comes_for_is_sent() {
    let stood_behind = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&stood_behind);
    every_schedule(move |sim| {
        let member = full_member(sim, FULL_FOR);
        let sent = sim.sent_to_group(GROUP_AT);
        let waits = Arc::new(Parker::new());
        let clock = sim.clock();
        sim.beside_idle_wait(|| true, {
            let (waits, clock) = (Arc::clone(&waits), sim.clock());
            move || {
                clock.advance_ms(FULL_FOR.div_ceil(1_000));
                waits.unpark();
            }
        });
        let (told, took) = scope(|threads| {
            let behind = threads.spawn(|| {
                waits.park();
                answer_on(&clock, &member, CongestionControl::Drop)
            });
            assert_eq!(
                answer_with(sim, &member, CongestionControl::Block).0,
                Ok(0),
                "had its room"
            );
            behind.join()
        });
        let its_turn = told == Ok(0);
        if its_turn {
            seen.fetch_add(
                member.takes.passed_behind.load(Ordering::SeqCst),
                Ordering::SeqCst,
            );
        } else {
            assert_eq!(told, Err(FanoutError::HeldConduit), "told a drop");
            assert!(took >= DROP_WAIT, "dropped within its wait: {took} us");
        }
        assert_eq!(
            sim.sent_to_group(GROUP_AT),
            sent + 2 + usize::from(its_turn),
            "the held frame and each put answered as sent"
        );
        SessionDrive::close(&*member);
    });
    assert!(
        stood_behind.load(Ordering::SeqCst) > 0,
        "CONTROL: a schedule in which the put found the other ahead of it, and was sent"
    );
}
