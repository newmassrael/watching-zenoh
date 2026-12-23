// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The close's hand-over of the rows to a reader that stands up beside it: a reader hands the rows'
//! close over only on a session its close released (`Session::hand_over_close`), and leaves a
//! session closed and not yet released to the close's own try of the seat.
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. The close runs
//! on a thread of its own, held by the test's seams at its mark (`Takes::close_marked`), while the
//! test's thread sits as the reader and stands up; a reader that lets go of the rows there is held
//! in the seat (`Takes::seated_let_go`) until the close returned. Every order of the two threads
//! is the runtime's model search (`faces::searches`); here the one order is made by the test.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{mpsc, Arc};

use super::sim::{each_seed, Sim};
use super::CatchAll;

/// A reader that stands up between the close's mark of the session and its release reads the
/// session closed while no row of it can close whole yet, and the close may find it still in the
/// seat when it tries it: the reader leaves the rows to the close, so the links go with the close.
/// The close is held at its mark (`Takes::close_marked`) until the reader stood up, and a reader
/// that let go of the rows there is held in the seat (`Takes::seated_let_go`) until the close
/// returned. CONTROL: the session held its link before. Turned red, one link held past the close,
/// by a reader that lets go of the rows on a session closed and not yet released
/// (`Session::hand_over_close`).
#[test]
fn a_reader_up_between_the_close_mark_and_its_release_leaves_the_rows_to_the_close() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert_eq!(
            engine.links_held(),
            1,
            "CONTROL: seed {seed:#x}: the session's link"
        );
        let (stand, stand_up) = mpsc::channel::<()>();
        let (stood, stood_up) = mpsc::channel::<()>();
        let (returned, close_returned) = mpsc::channel::<()>();
        let held_in_the_seat = Arc::new(AtomicBool::new(false));
        let reader = std::thread::current().id();
        let held = held_in_the_seat.clone();
        let told = stood.clone();
        *engine.takes.seated_let_go.lock().unwrap() = Some(Box::new(move |_| {
            if std::thread::current().id() == reader {
                held.store(true, SeqCst);
                told.send(()).expect("the close waits for the reader");
                let _ = close_returned.recv();
            }
        }));
        *engine.takes.close_marked.lock().unwrap() = Some(Box::new(move |_| {
            stand.send(()).expect("the reader sits");
            stood_up.recv().expect("the reader stands up");
        }));
        std::thread::scope(|threads| {
            let closing = engine.sit_as_reader(|| {
                let closing = threads.spawn(|| {
                    wz_capi_port::SessionDrive::close(&*engine);
                    let _ = returned.send(());
                });
                stand_up
                    .recv()
                    .expect("the close marked the session closed");
                closing
            });
            if !held_in_the_seat.load(SeqCst) {
                stood.send(()).expect("the close waits for the reader");
            }
            closing.join().expect("the close returns");
        });
        assert_eq!(
            engine.links_held(),
            0,
            "seed {seed:#x}: the links went with the close"
        );
    });
}
