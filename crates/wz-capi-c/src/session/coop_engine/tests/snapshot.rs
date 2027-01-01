// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the resource snapshot reads of a session: the messages its faces received, on sessions of
//! this library that meet in the simulated world (`crate::sim_world`), read once the world rests.

use super::pair::{alone, listens, Sender, BOTH_PATHS, LISTENERS};
use super::*;
use crate::sim_world::World;
use crate::snapshot::{
    wz_capi_c_snapshot_get_size, wz_capi_c_snapshot_poll, wz_capi_c_snapshot_read,
};

const ON: &str = "wz/coop/counted";

/// How many messages the faces of `session` received, as its engine reads them for a snapshot.
fn received(session: &z_owned_session_t) -> u64 {
    // SAFETY: a session of the test's, live for the call.
    let handle = unsafe { crate::session::session_handle(z_session_loan(session)) };
    handle
        .expect("an open session")
        .message_reading()
        .expect("an engine that counts")
        .messages
}

fn dials(world: &std::sync::Arc<World>) -> crate::sim_world::Node {
    let client = world.opened(
        &[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
        ],
        "a client dials",
    );
    world.turns_to_rest();
    client
}

/// A session counts the messages of each face it received, the handshake's among them, and keeps
/// the count of a face that is gone: a peer reads its reading as a total, which never falls. Turned
/// red by a session whose faces are not counted, or whose count goes with the face.
#[test]
fn a_session_counts_the_messages_its_faces_received_and_keeps_them() {
    for &(which, gateway) in LISTENERS {
        let world = World::new();
        let session = listens(&world, gateway);
        world.turns_to_rest();
        assert_eq!(received(&session), 0, "{which}: nobody dialled");
        let first = dials(&world);
        let met = received(&session);
        assert!(met >= 2, "{which}: the two messages of a dialler: {met}");
        let sender = Sender::new(&first, BOTH_PATHS[0], ON);
        sender.put(4);
        world.turns_to_rest();
        assert_eq!(received(&session), met + 1, "{which}: a put");
        sender.end();
        world.let_go([first]);
        world.turns_to_rest();
        let gone = received(&session);
        assert!(gone > met, "{which}: the face went with {gone}");
        let second = dials(&world);
        assert!(received(&session) >= gone + 2, "{which}: beside the next's");
        world.end([second, session]);
    }
}

/// The snapshot door records what the session's engine counted. The snapshot is the process's, and
/// no other test of this binary takes one, so the first poll here is the one the period lets
/// through. Turned red by a door that asks the engine nothing, whose record counts none.
#[test]
fn a_snapshot_records_the_messages_the_session_received() {
    let (world, session) = alone();
    let client = dials(&world);
    let counted = received(&session);
    assert!(counted > 0);
    let mut record = vec![0u8; wz_capi_c_snapshot_get_size()];
    let mut length = 0usize;
    // SAFETY: the session is live, the record writable for its length, and the length a local.
    unsafe {
        let mut taken = false;
        assert_eq!(
            wz_capi_c_snapshot_poll(z_session_loan(&*session), &mut taken),
            Z_OK
        );
        assert!(taken, "the first poll takes one");
        assert_eq!(
            wz_capi_c_snapshot_read(record.as_mut_ptr(), record.len(), &mut length),
            Z_OK
        );
    }
    let taken = wz_session_core::resource_snapshot::Snapshot::<
        { wz_session_core::caps::SNAPSHOT_HISTOGRAM_BUCKETS },
    >::from_bytes(&record[..length])
    .expect("the record reads back");
    assert_eq!(taken.messages, counted);
    world.end([client, session]);
}
