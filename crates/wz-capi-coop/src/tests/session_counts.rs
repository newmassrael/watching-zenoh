// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session counted since its open (`wz_capi_port::SessionApi::session_counts`): the
//! losses of every link it held and what it let go of, and the transport counters where the build
//! keeps them, kept past each link's life. The two
//! ends are the engine itself over a stream of the simulated world (`tests::sim`), a listener and
//! clients that dial it one after another, under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{SessionApi, SessionCounts, SessionDrive};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host each client opens its link from.
const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// A peer of the world that listens at [`LISTENER_AT`] and dials nothing.
fn listening(sim: &Sim) -> HandedSession {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            ..config
        })
        .listen(vec![format!("tcp/{LISTENER_AT}")]);
    sim.open_handed(SESSION_HOST, config)
}

/// A client of the world that dials the listener as zid `id`.
fn dialling(sim: &Sim, id: u8) -> HandedSession {
    let config = client_config()
        .with(|config| CoopConfig {
            zid: config_zid(id),
            ..config
        })
        .dial(vec![format!("tcp/{LISTENER_AT}")]);
    sim.open_handed(DIALLER_HOST, config)
}

/// What `side` counted since its open; the counts of an open session are always read.
fn counts(side: &HandedSession) -> SessionCounts {
    SessionApi::session_counts(&**side).expect("an open session reads its counts")
}

/// Whether `side` holds its one link, its declarations told both ways.
fn linked(side: &HandedSession) -> bool {
    side.face_link_facts_at(0)
        .is_some_and(|(_, _, facts)| facts.declarations_synced)
}

/// Every count of `later` is at least that of `earlier`.
fn never_fell(earlier: &SessionCounts, later: &SessionCounts) -> bool {
    let each = |counts: &SessionCounts| {
        [
            counts.tx_bytes,
            counts.rx_bytes,
            counts.tx_n_msgs,
            counts.rx_n_msgs,
            counts.links_lost,
            counts.declared_links_lost,
            counts.messages_lost,
            counts.frames_lost,
            counts.messages_dropped,
            counts.dispatch_dropped,
            counts.unread_key_dropped,
            counts.frames_missed,
            counts.frames_refused,
            counts.history_dropped,
            counts.history_not_kept,
        ]
    };
    each(earlier)
        .iter()
        .zip(each(later))
        .all(|(earlier, later)| *earlier <= later)
}

/// A build with no transport counters says so of each of them, and never that nothing was sent or
/// received; nothing was lost nor let go of, and the counts that say so are kept in either build.
/// Turned red by a count left at 0 where the build keeps none (`SessionCounts::NONE_KEPT`).
fn read_as_kept(counts: &SessionCounts, case: &str) {
    let transport = [
        counts.tx_bytes,
        counts.rx_bytes,
        counts.tx_n_msgs,
        counts.rx_n_msgs,
    ];
    if cfg!(feature = "transport-stats") {
        assert!(
            !transport.contains(&SessionCounts::UNREAD),
            "{case}: {counts:?}"
        );
    } else {
        assert_eq!(transport, [SessionCounts::UNREAD; 4], "{case}: {counts:?}");
    }
    assert_eq!(
        [
            counts.messages_lost,
            counts.frames_lost,
            counts.messages_dropped,
            counts.dispatch_dropped,
            counts.unread_key_dropped,
        ],
        [0; 5],
        "{case}: {counts:?}"
    );
    assert_eq!(
        counts.declared_links_lost == SessionCounts::UNREAD,
        !cfg!(feature = "link-loss-detail"),
        "{case}: {counts:?}"
    );
}

/// The listener's counts keep what each client's link counted once the link went, while the
/// session's live transport counters, which read the links up alone, lose it; a second client's
/// link counts on from there, and each departure moves `links_lost`. The CONTROL is the live
/// report, which falls to no byte received once each link went. Turned red by totals of
/// the links held alone (a retire left out where the supervisor lets a link go), by a count a
/// link's life resets, or by a closed session read as open.
#[test]
fn a_sessions_counts_keep_what_its_lost_links_counted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim);
        assert_eq!(
            counts(&listener).links_lost,
            0,
            "seed {seed:#x}: no link yet, none lost"
        );
        let mut before = counts(&listener);
        for (life, id) in [(1, 0xc1), (2, 0xc3)] {
            let client = dialling(&sim, id);
            sim.turns_until("the client's link to come up", || {
                linked(&listener) && linked(&client)
            });
            let up = counts(&listener);
            assert!(
                never_fell(&before, &up),
                "seed {seed:#x}, life {life}: {before:?} then {up:?}"
            );
            read_as_kept(&up, &format!("seed {seed:#x}, life {life}, up"));
            #[cfg(feature = "transport-stats")]
            assert!(
                up.rx_bytes > before.rx_bytes && up.tx_bytes > before.tx_bytes,
                "seed {seed:#x}, life {life}: the link's handshake was read, written and counted"
            );
            assert_eq!(up.links_lost, life - 1, "seed {seed:#x}, life {life}");
            #[cfg(feature = "transport-stats")]
            assert!(
                listener.transport_stats().rx.bytes > 0,
                "seed {seed:#x}, life {life}: the live report reads the link that is up"
            );
            SessionDrive::close(&*client);
            sim.turns_until("the listener to lose the link", || {
                listener.face_link_facts_at(0).is_none()
            });
            let gone = counts(&listener);
            assert!(
                never_fell(&up, &gone),
                "seed {seed:#x}, life {life}: {up:?} then {gone:?}"
            );
            assert_eq!(gone.links_lost, life, "seed {seed:#x}, life {life}");
            read_as_kept(&gone, &format!("seed {seed:#x}, life {life}, gone"));
            #[cfg(feature = "transport-stats")]
            assert!(
                gone.rx_bytes > before.rx_bytes,
                "seed {seed:#x}, life {life}: what the lost link received stays counted"
            );
            #[cfg(feature = "transport-stats")]
            assert_eq!(
                listener.transport_stats().rx.bytes,
                0,
                "CONTROL, seed {seed:#x}, life {life}: the live report reads no link up"
            );
            before = gone;
        }
        SessionDrive::close(&*listener);
        assert_eq!(
            SessionApi::session_counts(&*listener),
            None,
            "seed {seed:#x}: a closed session reads none"
        );
    });
}
