// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces of the session, as a connectivity plane reads them: a snapshot of the face the
//! session stands on, and the events a watcher is told when that face is lost and when the link
//! dialled again brings one up.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the router is
//! the world's stand-in, whose close ends the face, and the link is dialled again to a stand-in made
//! at the same address once the redial wait has passed on the session's clock, which the steps move.

use std::sync::{Arc, Mutex};

use wz_capi_port::SessionEngine;
use wz_session_core::face::{FaceEventKind, FaceSnapshot};
use wz_session_core::link::LinkKind;
use wz_session_core::link_life::LinkPhase;

use super::sim::{each_seed, Sim, SESSION_HOST, STAND_IN_AT};
use super::{CatchAll, Command, CoopConfig};
use crate::EngineHold;

/// What a watcher was told, in order: the event, the face's first zid byte and link count, and
/// how many faces stood when the sink reached back into the session.
type Told = Arc<Mutex<Vec<(FaceEventKind, u8, usize, usize)>>>;

/// The face is the router's: its zid, its role, one UDP link whose far end is the router's port,
/// and an outbound frame budget. A session with no link up stands on no face.
#[test]
fn a_session_reports_the_face_it_stands_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());

        let faces = engine.face_snapshots();
        assert_eq!(faces.len(), 1, "one link, one face");
        let face = &faces[0];
        assert_eq!(face.zid[..4], [0xc3; 4], "the router's zid");
        assert_eq!(face.zid[4..], [0; 12], "padded with zeros to sixteen");
        assert_eq!(face.whatami, 0, "a router, in its wire form");
        assert!(!face.is_multicast);
        assert_eq!(face.links.len(), 1);
        let link = &face.links[0];
        assert_eq!(link.kind, Some(LinkKind::Udp), "the stand-in speaks UDP");
        assert_eq!(link.dst, format!("udp/{STAND_IN_AT}"));
        assert!(
            link.src.starts_with(&format!("udp/{SESSION_HOST}:")),
            "{}",
            link.src
        );
        assert!(link.mtu > 0, "a negotiated outbound budget");
        assert_eq!(
            link.interfaces, None,
            "the NICs are not resolved, which reads as undetermined and not as none"
        );
        assert!(link.group.is_none(), "a unicast link");
    });
}

/// A watch asked of a closed session is refused as closed and its sink let go of: no face comes up
/// on it to tell.
#[test]
fn a_closed_session_refuses_a_face_watch() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        wz_capi_port::SessionDrive::close(&*engine);
        let watcher = Arc::new(|_: FaceEventKind, _: &FaceSnapshot| {});
        let held = Arc::downgrade(&watcher);
        let sink = wz_session_core::face::FaceEventSink::of_arc(watcher);
        assert_eq!(engine.watch_faces(sink), Err(wz_capi_port::Refusal::Closed));
        assert!(held.upgrade().is_none(), "the refused sink is let go of");
    });
}

/// A watcher is told when the face goes and when the link dialled again brings one up, in that
/// order and with what the face was. The face the open brought up is no event to a watcher that
/// came after it. The sink runs with the session free: it lists the faces from inside the event.
/// The lost link is not dialled again before its departure is told, so the face's one place never
/// holds the next arrival beside it: red where the loss dials at once. A watcher that stopped
/// hears no more.
#[test]
fn a_watcher_is_told_of_the_face_lost_and_the_one_dialled_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            redial_ms: Some(50),
            open_timeout_ms: 300,
            ..sim.config()
        });
        let told: Told = Arc::default();
        let into = told.clone();
        let reach = EngineHold::downgrade(&engine);
        let phases = Arc::new(Mutex::new(Vec::new()));
        let phases_into = phases.clone();
        let id = engine
            .watch_faces(wz_session_core::face::FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, face: &FaceSnapshot| {
                    let engine = reach.upgrade();
                    into.lock().unwrap().push((
                        kind,
                        face.zid[0],
                        face.links.len(),
                        engine
                            .as_ref()
                            .map_or(0, |engine| engine.face_snapshots().len()),
                    ));
                    phases_into
                        .lock()
                        .unwrap()
                        .push(engine.and_then(|engine| engine.dial_phase()));
                },
            )))
            .expect("an open session watches its faces");
        assert!(
            told.lock().unwrap().is_empty(),
            "CONTROL: the face the open brought up is no event to a later watcher"
        );
        assert_eq!(engine.face_snapshots().len(), 1, "it is a face that stands");

        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the face to be lost", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(
            *told.lock().unwrap(),
            [(FaceEventKind::Down, 0xc3, 1, 0)],
            "the face as it was, told with no face standing and the session free"
        );
        assert_eq!(
            phases.lock().unwrap().first().copied(),
            Some(Some(LinkPhase::Departing)),
            "the lost link waits for its departure to be told before it dials again"
        );
        assert!(
            !matches!(engine.dial_phase(), Some(LinkPhase::Up | LinkPhase::Closed)),
            "the life of the face lost walks its endpoints again: {:?}",
            engine.dial_phase()
        );

        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the link to be dialled again", || {
            told.lock().unwrap().len() >= 2
        });
        assert_eq!(
            told.lock().unwrap()[1],
            (FaceEventKind::Up, 0xc3, 1, 1),
            "the face that came up stands by the time it is told"
        );
        assert_eq!(
            engine.dial_phase(),
            Some(LinkPhase::Up),
            "the face told up stands on a life that is up"
        );

        assert!(engine.unwatch_faces(id));
        assert!(!engine.unwatch_faces(id), "a second stop finds nothing");
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the face to be lost again", || {
            engine.face_snapshots().is_empty()
        });
        assert_eq!(
            told.lock().unwrap().len(),
            2,
            "a watcher that stopped hears no more"
        );
    });
}

/// Walking the faces a row at a time allocates nothing: a row's ends are written into the row in
/// place under the session's lock, and the row is handed out whole. Turned red by a walk that
/// builds the face's snapshot or a list of them, which the control below shows allocates.
#[test]
fn walking_the_faces_a_row_at_a_time_allocates_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert!(
            engine.face_link_at(0).is_some(),
            "the session stands on a face"
        );
        let mut rows = 0;
        let allocations = super::redial_heap::counted(|| {
            while let Some(row) = engine.face_link_at(rows) {
                core::hint::black_box(&row);
                rows += 1;
            }
        });
        assert_eq!(rows, 1, "one link, one row");
        assert_eq!(allocations, 0, "the walk allocates nothing");
        let snapshots = super::redial_heap::counted(|| {
            core::hint::black_box(engine.face_snapshots());
        });
        assert!(snapshots > 0, "a snapshot of the same face allocates");
    });
}
