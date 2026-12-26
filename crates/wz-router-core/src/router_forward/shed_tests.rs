// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router closing the newest sessions when it holds more than it can keep ([`super::shed`]).

use super::egress_tests::{client_over, zid, RoomLink};
use super::test_session::SessionLinkActions;
use super::test_session::TestRouter as RouterForwarder;
use super::*;

/// A router holding `faces` sessions, ids 0 to `faces - 1`, and the actions of each.
fn router_holding(faces: u8) -> (RouterForwarder, Vec<Arc<SessionLinkActions>>) {
    let fwd = RouterForwarder::new(zid(0x01));
    let link = RoomLink::new(false);
    let held: Vec<_> = (0..faces)
        .map(|n| {
            let actions = client_over(&link, zid(0x10 + n));
            fwd.register(FaceId(u64::from(n)), &actions);
            actions
        })
        .collect();
    (fwd, held)
}

/// The newest sessions are the ones closed, as many as it takes to keep the number asked, and the
/// close is the one a session gets for a message that could not wait.
#[test]
fn the_newest_sessions_are_ordered_closed_and_the_oldest_are_kept() {
    let (fwd, held) = router_holding(5);
    let registry = fwd.shed_registry();
    assert_eq!(registry.live(), 5);
    assert_eq!(registry.shed_newest(3), 2, "five held, three kept: two go");
    let closing: Vec<bool> = held
        .iter()
        .map(|actions| actions.take_congestion_close())
        .collect();
    assert_eq!(
        closing,
        [false, false, false, true, true],
        "the two accepted last"
    );
    assert_eq!(registry.live(), 3, "those closing are not among those kept");
    assert_eq!(registry.total(), 2);
}

/// The registry is of the sessions held as it is first asked for, and of those that come up and leave
/// from then on; asked for again it is the same. Turned red by a registry made empty, or made again.
#[test]
fn a_registry_asked_for_late_holds_the_sessions_that_were_there() {
    let (fwd, _held) = router_holding(3);
    let registry = fwd.shed_registry();
    assert_eq!(registry.live(), 3);
    let link = RoomLink::new(false);
    fwd.register(FaceId(9), &client_over(&link, zid(0x40)));
    for left in [0, 1] {
        crate::router_inbound::RouterInbound::deregister(&fwd, FaceId(left));
    }
    assert_eq!(registry.live(), 2);
    assert!(Arc::ptr_eq(&registry, &fwd.shed_registry()));
}

/// Asking again for the number already kept closes nothing: a session on its way out is not
/// ordered out again, and the sessions that have not left the table yet are not counted as kept.
#[test]
fn asking_twice_for_the_same_number_closes_nothing_the_second_time() {
    let (fwd, held) = router_holding(5);
    let registry = fwd.shed_registry();
    assert_eq!(registry.shed_newest(3), 2);
    for actions in &held {
        let _ = actions.take_congestion_close();
    }
    assert_eq!(registry.shed_newest(3), 0);
    assert!(
        held.iter().all(|actions| !actions.take_congestion_close()),
        "no session was asked a second time"
    );
    assert_eq!(registry.total(), 2, "and the count does not move");
    // A lower number closes the newest of those still kept, not the ones already closing.
    assert_eq!(registry.shed_newest(1), 2);
    let closing: Vec<bool> = held
        .iter()
        .map(|actions| actions.take_congestion_close())
        .collect();
    assert_eq!(closing, [false, true, true, false, false]);
    assert_eq!(registry.total(), 4);
}

/// A router holding no more than it was asked to keep closes nothing.
#[test]
fn a_router_holding_no_more_than_it_keeps_closes_nothing() {
    let (fwd, held) = router_holding(3);
    let registry = fwd.shed_registry();
    assert_eq!(registry.shed_newest(3), 0);
    assert_eq!(registry.shed_newest(10), 0);
    assert!(held.iter().all(|actions| !actions.take_congestion_close()));
    assert_eq!(registry.total(), 0);
}

/// A session ordered closed stops asking for keepalives at once and its peer is told on the wire at
/// once, without waiting for the session's own drive loop: the sessions being closed are the load
/// the cut was meant to take off, and a peer that heard nothing would wait out its lease.
#[cfg(all(feature = "transport-keepalive", feature = "codec-close"))]
#[test]
fn a_session_ordered_closed_stops_its_keepalives_and_tells_its_peer_at_once() {
    let fwd = RouterForwarder::new(zid(0x01));
    let (kept_link, shed_link) = (RoomLink::new(false), RoomLink::new(false));
    let kept = client_over(&kept_link, zid(0x10));
    let shed = client_over(&shed_link, zid(0x11));
    fwd.register(FaceId(0), &kept);
    fwd.register(FaceId(1), &shed);
    for actions in [&kept, &shed] {
        actions.link.set_keepalive_armed(true);
    }
    let (kept_before, shed_before) = (kept_link.sent(), shed_link.sent());

    assert_eq!(fwd.shed_registry().shed_newest(1), 1);

    let armed = |actions: &SessionLinkActions| actions.link.keepalive_armed();
    assert!(
        armed(&kept),
        "the session that is kept goes on with its keepalives"
    );
    assert!(
        !armed(&shed),
        "the one ordered closed does not ask for another"
    );
    assert_eq!(
        kept_link.sent(),
        kept_before,
        "and the kept one is not written to"
    );
    assert_eq!(shed_link.sent(), shed_before + 1, "the peer is told, once");
    assert_eq!(
        shed_link.bytes().last(),
        Some(&(wz_session_core::close_reason::CloseReason::Unresponsive as u8)),
        "with the reason a node gives a session it cannot serve"
    );
    assert!(
        shed.take_congestion_close(),
        "and the machine is asked to take the session down"
    );
}

/// The one session named is asked to close, with no capacity control on the router, and a face the
/// router holds no more asks nothing of any. Turned red by a close handed to another face, or by an
/// answer that one was asked where none is held.
#[test]
fn a_face_asked_to_close_is_the_one_named_and_one_that_left_is_not_asked() {
    let (fwd, held) = router_holding(3);
    assert!(crate::router_inbound::RouterInbound::close_face(
        &fwd,
        FaceId(1)
    ));
    let closing: Vec<bool> = held
        .iter()
        .map(|actions| actions.take_congestion_close())
        .collect();
    assert_eq!(closing, [false, true, false]);
    fwd.deregister(FaceId(1));
    assert!(
        !crate::router_inbound::RouterInbound::close_face(&fwd, FaceId(1)),
        "it left"
    );
    assert!(held.iter().all(|actions| !actions.take_congestion_close()));
}

/// A session the router deregisters is no longer held by the registry, so that the registry holds
/// no handle to a session that is gone and does not count it among those it keeps.
#[test]
fn a_session_that_leaves_the_router_leaves_the_registry() {
    let (fwd, _held) = router_holding(4);
    let registry = fwd.shed_registry();
    fwd.deregister(FaceId(3));
    assert_eq!(registry.live(), 3);
    assert_eq!(registry.shed_newest(3), 0, "three held, three kept");
}
