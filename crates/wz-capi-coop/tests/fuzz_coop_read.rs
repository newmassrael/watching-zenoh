// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The body of the fuzz target `coop_read`, run on the inputs that once failed, so a change that
//! breaks the target's harness or brings a failure back is red where it is made and not on the
//! night's fuzzing.

#![cfg(all(feature = "queryable", feature = "runtime-plan"))]

use wz_test_panics as _;

use wz_capi_port::{PeerLists, SessionDrive};
use wz_host_test_support::fed_input::{advance_ms, CountingAlloc};

#[path = "support/coop_read.rs"]
mod fed;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// The empty input: a session opens over the far end's handshake and reads nothing. Turned red by
/// a harness whose link or config the engine no longer opens on, which fails every input alike, as
/// its link in a cell of the engine's table did.
#[test]
fn the_empty_input_opens_the_session() {
    fed::read(&[]);
}

/// The far end is the session's peer still once the clock moved by the most an input states between
/// two units, so what an input feeds past the first is read by a session that has a link. Turned red
/// by a handshake that states no lease: the link ends at the first instant the clock moves by, and
/// the target fuzzes a session with nothing to read.
#[test]
fn the_far_end_stands_as_the_clock_moves_between_two_units() {
    let queue = fed::Queue::default();
    let engine = fed::open(&queue, std::rc::Rc::new(|_: &[u8]| {}));
    for _ in 0..2 {
        advance_ms(u64::from(u8::MAX));
        assert_eq!(SessionDrive::read(&*engine, false), Ok(()));
        assert!(!engine.peer_identities().is_empty());
    }
}
