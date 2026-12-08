// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a row of a face's link names of where the session keeps what the link said as it came up
//! (`FaceLinkRow::said`), read back with no lock held between the two reads
//! (`CoopEngine::with_said_interfaces`): the face's record while that link stands, and nothing once
//! it went or the link dialled again came up at its place. Each test runs in the simulated world
//! (`tests::sim`) under each seed of its list, whose sockets name no NIC; the NICs a host's stack
//! names are `tests::link_accessors_host`'s.

use wz_session_core::face::SaidAt;

use super::sim::{each_seed, Sim};
use super::{CatchAll, Command, CoopConfig};

/// The row the session's one face stands on names its place and a generation, and the session
/// reads its record back by them while the link stands (the world's sockets name no NIC, so the
/// record holds none). Once the router closes the link the row names nothing, and once the link
/// dialled again comes up at the same place under a later generation the first row still names
/// nothing while the new one names its record. Turned red by a row that names no generation, by a
/// read that checks the place alone (the stale row then reads the new link's record), or by a
/// record kept past its link.
#[test]
fn a_row_names_its_links_record_alone_and_only_while_it_stands() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            redial_ms: Some(50),
            open_timeout_ms: 300,
            ..sim.config()
        });
        let (first, _) = engine
            .face_link_at(0)
            .expect("the face the open brought up");
        assert_ne!(
            first.said,
            SaidAt::NONE,
            "seed {seed:#x}: the row names its link"
        );
        assert_eq!(
            engine.with_said_interfaces(first.said, |names| names.is_some()),
            Some(false),
            "seed {seed:#x}: read while the link stands; the world's sockets name no NIC"
        );
        assert_eq!(
            engine.with_said_interfaces(SaidAt::NONE, |_| ()),
            None,
            "seed {seed:#x}: a row that names no link reads nothing"
        );

        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the face to be lost", || {
            engine.face_link_at(0).is_none()
        });
        assert_eq!(
            engine.with_said_interfaces(first.said, |_| ()),
            None,
            "seed {seed:#x}: the link went"
        );

        let _router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the link to be dialled again", || {
            engine.face_link_at(0).is_some()
        });
        let (again, _) = engine.face_link_at(0).expect("the face dialled again");
        assert_eq!(
            again.said.place, first.said.place,
            "CONTROL, seed {seed:#x}: the link dialled again came up at the same place"
        );
        assert_ne!(
            again.said.generation, first.said.generation,
            "seed {seed:#x}: a later link is a later generation"
        );
        assert_eq!(
            engine.with_said_interfaces(first.said, |_| ()),
            None,
            "seed {seed:#x}: the first row names nothing at the place another link took"
        );
        assert_eq!(
            engine.with_said_interfaces(again.said, |_| ()),
            Some(()),
            "seed {seed:#x}: the new row names the new link's record"
        );
    });
}
