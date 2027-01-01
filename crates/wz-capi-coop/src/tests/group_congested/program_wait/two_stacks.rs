// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What waits for the program's full stack in a session that holds the system's sockets beside it, whose
//! every wait is one of the system's: a send's names the bell the program's links ring, and not the wake
//! the session's reader sleeps on.

use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
use wz_runtime_coop::session_drive::LOOK_US;
use wz_session_core::app_transport::SessionTransport;

use super::{opens, Member, Stacks};
use crate::either_links::EitherLinks;
use crate::tests::sim::{each_seed, SeededEntropy, Sim, SimIpLinks, SESSION_HOST};
use crate::ComposedLinks;

/// The place every socket of the two stacks fits.
type Place = crate::OneOf<<SimIpLinks as ComposedLinks>::Place, crate::app_link::AppSockets>;
type Sockets = <SimIpLinks as ComposedLinks>::PlacedIn<Place>;
type Program = crate::app_link::AppLinks<crate::LinkCount, Place, SeededEntropy>;
type BothStacks = EitherLinks<Sockets, Program>;

impl Stacks for BothStacks {
    fn over(sim: &Sim, program: SessionTransport) -> Self {
        EitherLinks::both(
            sim.ip_links::<SeededEntropy>(SESSION_HOST)
                .placed_in::<Place>(),
            crate::app_link::AppLinks::new(program)
                .counted_by::<crate::LinkCount>()
                .drawing::<SeededEntropy>()
                .placed_in::<Place>(),
        )
    }
}

/// [`super::a_put_never_looks_at_the_programs_full_stack_by_the_clock`], beside the system's sockets.
/// Turned red by waits over both stacks that park for the room of no link of the program's
/// (`JoinedWaits::parks_for_room`).
#[test]
fn a_put_beside_sockets_never_looks_at_the_programs_full_stack_by_the_clock() {
    super::puts_never_look::<BothStacks>();
}

/// [`super::a_put_leaves_as_the_program_says_its_stack_has_room`], beside the system's sockets.
#[test]
fn a_put_beside_sockets_leaves_as_the_program_says_its_stack_has_room() {
    super::puts_leave_as_told::<BothStacks>();
}

/// [`super::a_get_never_looks_at_the_programs_full_stack_by_the_clock`], beside the system's sockets.
/// Turned red as the put's is.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_get_beside_sockets_never_looks_at_the_programs_full_stack_by_the_clock() {
    super::gets_never_look::<BothStacks>();
}

/// [`super::a_get_leaves_as_the_program_says_its_stack_has_room`], beside the system's sockets.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_get_beside_sockets_leaves_as_the_program_says_its_stack_has_room() {
    super::gets_leave_as_told::<BothStacks>();
}

/// A close waits for the program's full stack with no wait of it bounded at a look, and sends what its
/// group is owed once the program has room. The CONTROLs are the stack that took nothing before, and the
/// close that waited. Turned red by a close that names no room of a program's link beside sockets
/// (`Session::rest_for_groups`).
#[test]
fn a_close_beside_sockets_waits_for_the_room_the_programs_stack_makes() {
    const KEY: &str = "demo/untold/beside";
    each_seed(|seed| {
        let member = Member::<BothStacks>::quiet(seed);
        let step = || {
            for _ in 0..8 {
                SessionDrive::step_once(&*member.engine, 0).expect("the session steps");
            }
        };
        step();
        let told = || {
            let took = member.stack.took.lock().unwrap();
            let names = |datagram: &&Vec<u8>| {
                let mut texts = datagram.windows(KEY.len());
                texts.any(|bytes| bytes == KEY.as_bytes())
            };
            took.iter().filter(names).count()
        };
        *member.stack.room.lock().unwrap() = 0;
        (member.engine)
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the token is declared");
        step();
        assert_eq!(told(), 0, "CONTROL: the full stack takes nothing");
        let (stack, transport) = (member.stack.clone(), member.transport.clone());
        member
            .sim
            .beside_idle_wait(|| true, move || opens(&stack, &transport));
        let _ = member.sim.take_waits();
        SessionDrive::close(&*member.engine);
        let waits = member.sim.take_waits();
        assert!(!waits.is_empty(), "CONTROL: the close waited");
        assert!(!waits.contains(&LOOK_US), "{waits:?}");
        assert_eq!(told(), 1);
    });
}
