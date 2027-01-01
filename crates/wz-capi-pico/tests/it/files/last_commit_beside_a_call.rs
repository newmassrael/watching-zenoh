// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The last commit of a receive a program's stack was lent a place for, made on a thread of the
//! program's own in a build of one thread (`single-thread`), while the thread that calls the library
//! is in it: the commit gives back the memory of a session dropped before it, beside the library's
//! own takes of memory. The two threads and the locks between them are the model checker's
//! (`wz_host_sync::model`).

// The session is driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport-lend",
    feature = "memory-provider",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "single-thread",
    feature = "model"
))]

use wz_capi_pico::app_transport::{
    zext_transport_drop, zext_transport_loan, zext_transport_move, zext_transport_storage_size,
};
use wz_capi_pico::receive_place::{
    zext_receive_place_t, zext_transport_receive_commit, zext_transport_receive_lend,
};
use wz_capi_pico::{z_config_drop, z_config_move, Z_OK};
use wz_host_sync::model::{check_with, scope, Search, STUCK};
use wz_host_test_support::program_storage::ProgramStorage;

use crate::still_program::{config, end, listening, over, Program};

/// The locator each run's sessions listen on, each over a transport of its own.
const LOCATOR: &std::ffi::CStr = c"tcp/192.0.2.1:7447";

/// Every schedule that switches away from a thread that could go on at most once: a run opens and
/// closes two sessions, so a second switch is a search of many times the runs.
const SEARCH: Search = Search {
    preemptions: 1,
    runs: 100_000,
    stuck: STUCK,
    sampled: None,
    bounded: true,
};

/// The last commit gives back a dropped session's memory and the transport, on the thread that makes
/// it, while the library's own thread takes memory and gives it back: a config made and dropped, and
/// a session's end. Wherever in those the commit falls, both sides are done and the transport went
/// once. Turned red by the memory of the sessions behind the build's own lock (`memory_provider`), a
/// flag there, whose take fails while the other thread holds it.
#[test]
fn a_last_commit_gives_back_beside_a_call_of_the_library() {
    let _program = crate::programs::admit();
    let runs = check_with(SEARCH, || {
        let (program, other) = (Program::default(), Program::default());
        let (storage, others) = (
            ProgramStorage::of(zext_transport_storage_size),
            ProgramStorage::of(zext_transport_storage_size),
        );
        // SAFETY: each slot is this run's, and the storages and the programs outlive their
        // transports.
        let (mut place, beside) = unsafe {
            let mut transport = over(&program, &storage);
            let lent = listening(&transport, LOCATOR);
            let link = program.accept(&transport, 0);
            let mut place: zext_receive_place_t = std::mem::zeroed();
            place.struct_size = size_of::<zext_receive_place_t>();
            assert_eq!(
                zext_transport_receive_lend(zext_transport_loan(&transport), link, &mut place),
                Z_OK
            );
            zext_transport_drop(zext_transport_move(&mut transport));
            end(lent);
            let mut transport = over(&other, &others);
            let beside = listening(&transport, LOCATOR);
            zext_transport_drop(zext_transport_move(&mut transport));
            (place, beside)
        };
        assert_eq!(program.dropped(), 0, "CONTROL: the loan is out");
        /// The place, for the thread of the program's that commits it.
        struct Handed(zext_receive_place_t);
        // SAFETY: the loan's own words, which the thread that holds the place alone reads.
        unsafe impl Send for Handed {}
        place.struct_size = size_of::<zext_receive_place_t>();
        let handed = Handed(place);
        scope(|threads| {
            threads.spawn(move || {
                let mut handed = handed;
                // SAFETY: a place lent and not committed, given back with nothing received.
                let code = unsafe { zext_transport_receive_commit(&mut handed.0, 0) };
                assert_eq!(code, Z_OK);
            });
            // SAFETY: a config of this frame, dropped once.
            unsafe {
                let mut made = config();
                z_config_drop(z_config_move(&mut made));
            }
            end(beside);
        });
        assert_eq!(
            program.dropped(),
            1,
            "the transport went with the last commit"
        );
        assert_eq!(other.dropped(), 1, "and the other's with its session");
    });
    assert!(
        runs > 1,
        "CONTROL: the commit falls in more places than one"
    );
}
