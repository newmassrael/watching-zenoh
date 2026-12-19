// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a row of a face's link names of where the session keeps what the link said as it came up
//! (`FaceLinkRow::said`), read back with no lock held between the two reads
//! (`Session::with_said_link`): the face's record while that link stands, and nothing once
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
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let (first, _) = engine
            .face_link_at(0)
            .expect("the face the open brought up");
        assert_ne!(
            first.said,
            SaidAt::NONE,
            "seed {seed:#x}: the row names its link"
        );
        assert_eq!(
            engine.with_said_link(first.said, |said| said.interfaces.is_some()),
            Some(false),
            "seed {seed:#x}: read while the link stands; the world's sockets name no NIC"
        );
        assert_eq!(
            engine.with_said_link(SaidAt::NONE, |_| ()),
            None,
            "seed {seed:#x}: a row that names no link reads nothing"
        );

        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the face to be lost", || {
            engine.face_link_at(0).is_none()
        });
        assert_eq!(
            engine.with_said_link(first.said, |_| ()),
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
            engine.with_said_link(first.said, |_| ()),
            None,
            "seed {seed:#x}: the first row names nothing at the place another link took"
        );
        assert_eq!(
            engine.with_said_link(again.said, |_| ()),
            Some(()),
            "seed {seed:#x}: the new row names the new link's record"
        );
    });
}

/// What the client's row and the listener's read back of the priorities their links serve.
#[cfg(feature = "listen")]
type Settled = (Option<(u8, u8)>, Option<(u8, u8)>);

/// The priorities the links of a client of `offers` and of the listener it dialled serve, as each
/// end's row reads them back (`SaidLink::priorities`), the client dialling the listener's
/// endpoint with `tail` after it.
#[cfg(all(feature = "push", feature = "listen"))]
fn priorities_over(sim: &Sim, offers: fn() -> crate::tests::Stated, tail: &str) -> Settled {
    use super::transport_mode::{dialler, listener};
    let (listener, endpoint) = listener(sim, offers());
    let client = dialler(sim, &listener, &format!("{endpoint}{tail}"), offers());
    let read = |engine: &super::sim::HandedSession| {
        let (row, _) = engine.face_link_at(0).expect("the face's link");
        engine
            .with_said_link(row.said, |said| said.priorities)
            .expect("the link stands")
    };
    (read(&client), read(&listener))
}

/// What a link's row reads back of the priorities the link serves, as upstream's link reports
/// them (`zenoh/src/api/info.rs` @ `let priorities = if is_qos {`): none at either end of a
/// session whose handshake negotiated no QoS; every priority, from `Control` (0) to `Background`
/// (7), where both ends negotiated QoS and no endpoint states a band; and the band an endpoint
/// states (`prio=6-7`) at both ends, the listener taking the band the client's link offered.
/// Turned red by a record that keeps no priorities of its link, one that answers a session of no
/// QoS, or a band read from one end's offer alone.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_link_reads_back_the_priorities_its_handshake_settled() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            priorities_over(&sim, super::client_config, ""),
            (None, None),
            "seed {seed:#x}: no QoS"
        );
    });
    #[cfg(feature = "transport-qos")]
    {
        fn qos() -> crate::tests::Stated {
            super::client_config().with(|config| CoopConfig {
                transport_mode: Some(crate::SessionTransport::Qos),
                ..config
            })
        }
        each_seed(|seed| {
            let sim = Sim::new(seed);
            assert_eq!(
                priorities_over(&sim, qos, ""),
                (Some((0, 7)), Some((0, 7))),
                "seed {seed:#x}: QoS with no band"
            );
        });
        #[cfg(feature = "session-extqos")]
        each_seed(|seed| {
            let sim = Sim::new(seed);
            assert_eq!(
                priorities_over(&sim, qos, "?prio=6-7"),
                (Some((6, 7)), Some((6, 7))),
                "seed {seed:#x}: the band the dial's endpoint states"
            );
        });
    }
}
