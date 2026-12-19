// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A dial under way does not hold the session. The read step redials a lost link with the session
//! held; a dial is begun there and asked at each step, never waited for, so a call that takes the
//! session (a close, a question about the peers) gets it while the dial's connection is still
//! being made. A program of one thread redials in its own read, the same step, which a dial under
//! way holds no longer than a step that dials nothing.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list. The session's
//! dials, once the test says so, are begun and never answered (`DialPlan::Unanswered`): the way of
//! a connect to a host that does not answer, or one that refuses only after retries of its own. A
//! dial of that plan made the waiting way (`SessionLinks::open_initiator`) would hold its caller
//! for good, which fails the test where the dial is made.

use wz_capi_port::{PeerLists, SessionDrive};
use wz_session_core::link_life::LinkPhase;

use super::sim::{each_seed, DialPlan, Dials, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;

/// The session opens over a dial made at once; its router goes, and the program's reads redial it
/// with a dial that is never answered. Each read returns with the dial under way, a question about
/// the peers is answered, and the close returns, the session closed. Turned red by a read that
/// redials the waiting way (`SessionLinks::open_initiator`), which holds it for good, and by a
/// read that begins the dial under way again.
#[test]
fn a_dial_under_way_holds_no_read_and_no_close() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                ..config
            }),
            &dials,
        );

        dials.plan(DialPlan::Unanswered);
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the lost link to be dialled again", || {
            dials.count() >= 1
        });
        // The lost link is dialled again at once from the first endpoint, and the dial under way
        // is the life of the face's record: a read that drove a life of its own, or backed off
        // before dialling a link that was up, leaves the face's life elsewhere.
        assert_eq!(
            engine.dial_phase(),
            Some(LinkPhase::Dialing { row: 0 }),
            "the face's life dials the first endpoint again"
        );

        // The dial begun, a read asks it and goes on.
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(dials.count(), 1, "a read asks the dial under way");
        assert!(engine.peer_identities().is_empty(), "the link is lost");

        SessionDrive::close(&*engine);
        assert!(SessionDrive::is_closed(&*engine));
    });
}

/// A face an attach dials with a dial that is never answered is given up once the open's time is
/// over and not before, though nothing its dial brings moves its life: the read looks at that life
/// by the time the attach left it, and the face is dialled once. CONTROL: the dial role's link, up
/// over the stand-in, stands. Turned red by a read that keeps no time for a dial it did not begin,
/// whose face then dials for good (`Session::attach_face` arming no entry of the face's life).
#[cfg(feature = "listen")]
#[test]
fn an_attached_dial_never_answered_is_given_up_in_its_time() {
    /// The open's time, in milliseconds.
    const OPEN_MS: u64 = 300;
    /// The session's clock moves this much a step.
    const STEP_MS: u64 = 10;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                open_timeout_ms: OPEN_MS,
                ..config
            }),
            &dials,
        );

        dials.plan(DialPlan::Unanswered);
        engine
            .attach_face("tcp/127.0.0.1:7")
            .expect("the attach begins its dial");
        assert_eq!(dials.count(), 1, "the attach began one dial");
        let dialing = || matches!(engine.face_phase(1), Some(LinkPhase::Dialing { .. }));
        assert!(dialing(), "the attached face dials");

        for _ in 0..(OPEN_MS / STEP_MS - 1) {
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            sim.turn();
            sim.advance_ms(STEP_MS);
        }
        assert!(
            dialing(),
            "the attached face dials until the open's time is over"
        );
        sim.steps_with_time(&engine, 10, "the attached dial to be given up", || {
            !dialing()
        });
        assert_eq!(dials.count(), 1, "an attached face is dialled once");
        assert_eq!(
            engine.dial_phase(),
            Some(LinkPhase::Up),
            "CONTROL: the dial role's link stands"
        );
        SessionDrive::close(&*engine);
    });
}

/// Where the second stand-in accepts, beside the first's address, and the node it answers as.
#[cfg(feature = "listen")]
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
    7447,
);
#[cfg(feature = "listen")]
const SECOND_ZID: u8 = 0xc5;

/// An attach whose dial is refused as it begins leaves the place it was to take, and the read's
/// row made there, as a face that went leaves them: the read walks no row more, and the next
/// attach takes that place where `max_faces` admits one face beside the dial role's. CONTROL: the
/// next attach's face is placed there and comes up. Turned red by an attach that holds its place
/// or its row before its dial begins and keeps them on the refusal (`AddedFaces::dial_face`).
#[cfg(feature = "listen")]
#[test]
fn an_attach_refused_as_its_dial_begins_leaves_its_place_to_the_next() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                max_faces: 1,
                ..config
            }),
            &dials,
        );
        let second = format!("udp/{SECOND_AT}");
        #[cfg(all(feature = "query", feature = "queryable", feature = "threads"))]
        let walked = engine.walked_rows();

        dials.plan(DialPlan::HeldThenRefused(0));
        assert!(
            engine.attach_face(&second).is_err(),
            "seed {seed:#x}: the dial is refused as it begins"
        );
        assert_eq!(engine.face_phase(1), None, "no face holds the place");
        #[cfg(all(feature = "query", feature = "queryable", feature = "threads"))]
        assert_eq!(engine.walked_rows(), walked, "the read walks no row more");

        dials.plan(DialPlan::Made);
        engine
            .attach_face(&second)
            .expect("the next attach is given the place");
        assert!(
            engine.face_phase(1).is_some(),
            "CONTROL: the next attach's face holds the place"
        );
        sim.steps_until(&engine, 0, "the attached face up", || {
            engine.faces_up() == 2
        });
        SessionDrive::close(&*engine);
    });
}
