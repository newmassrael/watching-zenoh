// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read's look at its link waits for no send: a dial whose link is written in the face's row
//! is begun only once the parts of the row's last link went, and a begin that finds them held by a
//! send leaves the face's send place a tell and the life its dial owed; the look the place's
//! holder wakes the read for, once it lets go, begins the dial (`Session::dial_left`). What the
//! read's step writes on the link waits for that place, for one write: a send holds it for no
//! wait of its own (`DirectSink::sends`).
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list. The send
//! that holds the parts is the test's own thread holding the dial role's place
//! (`holding_the_dial_send_place`), taken between the read's step of the loss and its look at it,
//! and the read runs on a thread of its own, which returns from every read after that step while
//! the place is held. A dial
//! is made as it begins (`DialPlan::Made`), so it writes the row's place for its link as it is
//! begun, in the look that lost the last link. Who wakes the read once the place is let go of,
//! whatever the place holds then, is the runtime's search (`faces::tests::searches`); here the
//! reads are made by the test.

use core::sync::atomic::Ordering;
#[cfg(feature = "push")]
use std::cell::RefCell;
#[cfg(feature = "push")]
use std::rc::Rc;

use wz_capi_port::SessionDrive;
#[cfg(feature = "push")]
use wz_capi_port::WireKey;
use wz_session_core::link_life::LinkPhase;
#[cfg(feature = "push")]
use wz_session_core::locality::Locality;
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;
#[cfg(feature = "push")]
use wz_session_core::qos::CongestionControl;

use super::ended_look::hold_the_ended_look;
#[cfg(feature = "push")]
use super::sim::{beside_the_next_withheld_room, room_for_one_write, STAND_IN_AT};
use super::sim::{each_seed, DialPlan, Dials, Sim};
#[cfg(feature = "push")]
use super::ROUTER_ZID;
use super::{CatchAll, Command};
use crate::CoopConfig;
#[cfg(feature = "push")]
use crate::EngineHold;

/// The reads the read's thread makes at most to reach the dial it leaves owed.
const READS: usize = 4_096;

/// The puts that each wait for room in [`a_send_that_waits_for_room_holds_no_place_from_the_read`].
#[cfg(feature = "push")]
const WAITING: usize = 3;

/// The session's wait between rounds of dials. Only its presence is read: a session with none
/// ends with its link, and the first round after a loss is dialled at once.
const REDIAL_MS: u64 = 50;

/// A link lost, a send taking the dial role's place between the read's step of the loss and its
/// look at it (`hold_the_ended_look`): the look lets the lost link go, whose parts the send holds,
/// and the dial that would write the next link in the row finds them held, so it is not begun: the
/// life owes it. That read and every one after it return while the send holds the place, the send
/// takes the session's lock meanwhile, and nothing is dialled. Once the send lets go, the reads
/// begin the owed dial once, and its link comes up.
///
/// # Control
///
/// The same loss with the place free: the next link comes up on one dial, none left owed.
///
/// Turned red by a look that waits for the place (the read's thread never returns while the send
/// holds it), a dial begun while the last link's parts are held (a dial counted while it is held),
/// an owed dial never begun once the place is free (no link up), or one begun twice (a second
/// dial).
#[test]
fn a_dial_that_finds_the_last_links_parts_held_is_owed_and_begun_once_they_went() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(REDIAL_MS),
                ..config
            }),
            &dials,
        );

        // CONTROL: a loss with the place free.
        let left = engine.takes.dials_left.load(Ordering::SeqCst);
        router.send(Command::Close);
        drop(router);
        let router = sim.stand_in(CatchAll::None);
        dials.plan(DialPlan::Made);
        sim.reads_until(
            &engine,
            "CONTROL: the lost link to be dialled again",
            || dials.count() >= 1,
        );
        sim.reads_until(&engine, "CONTROL: the next link up", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        assert_eq!(dials.count(), 1, "CONTROL: one dial made the next link");
        assert_eq!(
            engine.takes.dials_left.load(Ordering::SeqCst),
            left,
            "CONTROL: no dial left owed"
        );

        // The loss again, a send holding the place from the read's step of the loss on.
        router.send(Command::Close);
        drop(router);
        let _router = sim.stand_in(CatchAll::None);
        dials.plan(DialPlan::Made);
        // The read's thread is handed the engine by reference.
        let session = &*engine;
        std::thread::scope(|scope| {
            let look = hold_the_ended_look(&engine.takes);
            let reading = scope.spawn(move || {
                for _ in 0..READS {
                    if session.dial_owed().is_some() {
                        break;
                    }
                    let _ = SessionDrive::read(session, false);
                }
            });
            look.ended();
            let held = engine.holding_the_dial_send_place(|| {
                look.goes_on();
                reading
                    .join()
                    .expect("the read's thread returns while the place is held");
                // The send that holds the place takes the session's lock here, as a send may.
                assert!(engine.dial_owed().is_some(), "the life owes its dial");
                assert_eq!(dials.count(), 0, "nothing dialled while the parts are held");
                assert_ne!(
                    engine.dial_phase(),
                    Some(LinkPhase::Up),
                    "no link up while the place is held"
                );
            });
            held.expect("the dial role's place holds the lost link's parts");
        });
        sim.reads_until(&engine, "the owed dial's link up", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        assert_eq!(dials.count(), 1, "the owed dial begun once");
        assert!(
            engine.takes.dials_left.load(Ordering::SeqCst) > left,
            "the owed dial begun by a look, not by the life's own dial"
        );
    });
}

/// Run `beside` inside the next wait for room withheld and inside each one after it, for as long
/// as it answers that it runs again.
#[cfg(feature = "push")]
fn beside_each_wait(mut beside: impl FnMut() -> bool + 'static) {
    beside_the_next_withheld_room(move || {
        if beside() {
            beside_each_wait(beside);
        }
    });
}

/// A send whose link has no room holds no place while it waits, so the read that writes on that
/// link (`DirectSink::sends`) waits for one write and never for a peer's reads: at each wait of
/// each of a client's blocking puts the dial role's place is free, and room for one write ends the
/// put that waits, which is answered as sent.
///
/// CONTROL: the place is free with no put made, and [`WAITING`] waits ran.
///
/// Turned red by a put that waits for room with its face's place held (`Session::until_room`).
#[cfg(feature = "push")]
#[test]
fn a_send_that_waits_for_room_holds_no_place_from_the_read() {
    /// The most blocking puts made to come to [`WAITING`] waits: the stream takes the first's
    /// frame or owes it, and those after it ask for room.
    const PUTS_AT_MOST: usize = 4 * WAITING;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&client);
        assert!(
            client.send_place_is_free(),
            "CONTROL: no send, no holder (seed {seed:#x})"
        );
        sim.withhold_room(STAND_IN_AT);
        let found = Rc::new(RefCell::new(Vec::new()));
        {
            let found = Rc::clone(&found);
            let client = EngineHold::clone(&client);
            beside_each_wait(move || {
                found.borrow_mut().push(client.send_place_is_free());
                room_for_one_write(STAND_IN_AT);
                found.borrow().len() < WAITING
            });
        }
        for _ in 0..PUTS_AT_MOST {
            if found.borrow().len() == WAITING {
                break;
            }
            let sent = client.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            assert!(sent.is_ok(), "room for one write ends the wait: {sent:?}");
        }
        assert_eq!(
            *found.borrow(),
            [true; WAITING],
            "the place is free at every wait (seed {seed:#x})"
        );
    });
}
