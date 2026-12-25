// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A handshake the arena has no room for is dropped and counted, with the channel's own code.
//! The arena of this binary is the shared 256 KiB of the other tests, so held sessions run it
//! out; the listener counts each connection it took and ended (`TlsListener::dropped`) and keeps
//! the code of the latest (`TlsListener::last_drop`).
//!
//! It drives the channel's C side, which only `vendored` builds, as the other tests here that do.

#![cfg(feature = "vendored")]

use wz_test_panics as _;

mod common;
#[path = "common/memory.rs"]
mod memory;

use rcgen::ExtendedKeyUsagePurpose;

use common::{client_config, library, Authority};
use memory::{at, Network};
use wz_runtime_coop::stream_link::StreamListen;
use wz_tls_mbedtls::channel::{Identity, TlsError};
use wz_tls_mbedtls::stream::{AcceptBudget, ChainTrust, TlsDial};

/// A clock that stands still: no handshake is dropped for its time.
fn standing_ms() -> u64 {
    0
}

#[test]
fn a_handshake_the_arena_has_no_room_for_is_dropped_counted_and_names_a_code() {
    let _library = library();
    let network = Network::new();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let identity: &'static Identity = Box::leak(Box::new(server.identity()));

    let dial = TlsDial::chain(
        network.dial(),
        ChainTrust {
            identity: Some(identity),
            roots: None,
            mutual: false,
            verify_name: false,
        },
    )
    .with_accept(AcceptBudget {
        clock: standing_ms,
        timeout_ms: 2_000,
    });
    let listener = dial.listen_counted(at(0)).expect("the port opens");
    let port = listener.local().port();

    // Clients that finish the handshake and then hold the connection open.
    let config = client_config(&authority, None);
    let mut accepted = Vec::new();
    for _ in 0..80 {
        network.hold(port, config.clone());
        // An arena with no room for the session itself is an error the caller is given; one with
        // no room for the handshake is nothing to accept. Both are counted drops.
        match network.until(|| listener.accepted().transpose()) {
            Some(Ok(stream)) => accepted.push(stream),
            Some(Err(_)) | None => break,
        }
    }

    eprintln!(
        "ARENA accepted={} dropped={} last_drop={:?}",
        accepted.len(),
        listener.dropped(),
        listener.last_drop()
    );
    assert!(
        listener.dropped() > 0,
        "the arena did not run out within {} sessions",
        accepted.len()
    );
    assert_eq!(
        listener.last_drop(),
        Some(TlsError::OutOfMemory),
        "an arena with no room is the channel's out-of-memory"
    );
}
