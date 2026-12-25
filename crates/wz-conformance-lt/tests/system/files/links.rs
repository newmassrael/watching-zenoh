// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the links tell of the sockets they are over: a tap that keeps nothing, and an upper tester
//! that is dialled or is not there.

use std::io::{self, Read};
use std::sync::Arc;

use sce_rust_runtime::test::SystemAdapter;
use wz_conformance_lt::adapter::{LinkEnd, LiveAdapter};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::fault::{Fault, HostError, Opening, Unmade};
use wz_conformance_lt::stream_link::Heard;
use wz_host_test_support::refusing_port;
use wz_host_test_support::stall::until;

use crate::world::{batch, environment, linked, listening, octets, rest, Full, KEY};

/// The refusal of [`Full`].
fn full() -> HostError {
    HostError {
        kind: io::ErrorKind::StorageFull,
        text: "full".to_string(),
    }
}

#[test]
fn a_tap_that_refuses_octets_is_heard_and_the_link_goes_on() {
    let (mut link, heard, mut peer) = linked(Arc::new(Full), &Cancel::default());
    let message = batch(&[1]);
    assert_eq!(link.write(&message, None), Ok(0..=0));
    let mut written = vec![0u8; message.len()];
    peer.read_exact(&mut written).expect("the write");
    assert_eq!(written, message);
    let said = until("the refusal", || heard.try_recv().ok());
    assert_eq!(said, Heard::Untapped(KEY, full()));
}

/// The run asks for nothing after the send, so only the adapter's end hears the refusal.
#[test]
fn a_tap_that_refuses_the_last_octets_is_a_fault_once_the_adapter_is_gone() {
    let (_implementation, address) = listening();
    let mut adapter = LiveAdapter::new(environment(Some(Arc::new(Full))));
    let end = LinkEnd::Dial {
        to: address,
        from: None,
    };
    adapter
        .link("link", end, "StreamBatch", None)
        .expect("the link");
    adapter.send("link", &octets("StreamBatch", &batch(&[1])), 0);
    let faults = adapter.faults();
    drop(adapter);
    assert_eq!(
        *faults.lock().unwrap(),
        [Fault::Untapped {
            port: "link".to_string(),
            error: full(),
        }]
    );
}

/// The port of a channel that was not made is free: a second dial is refused by the address, not
/// by a port the adapter holds.
#[test]
fn an_upper_tester_that_does_not_listen_is_told_from_a_link() {
    let gone = refusing_port();
    let mut adapter = LiveAdapter::new(environment(None));
    for _ in 0..2 {
        let refused = adapter
            .dial_tmp("ut", gone.addr(), "TmpUpper", 8)
            .expect_err("nothing listens");
        assert_eq!(refused.what, Opening::UpperTester);
        assert!(
            matches!(refused.why, Unmade::Undialled { to, from: None, .. } if to == gone.addr()),
            "{refused:?}"
        );
    }
}

#[test]
fn the_channel_to_the_upper_tester_is_dialled() {
    let (upper, address) = listening();
    let mut adapter = LiveAdapter::new(environment(None));
    adapter
        .dial_tmp("ut", address, "TmpUpper", 8)
        .expect("the channel");
    let (mut peer, _) = upper.accept().expect("the dial");
    adapter.send("ut", &octets("TmpLower", &[0xa1]), 0);
    drop(adapter);
    assert_eq!(rest(&mut peer), [0, 0, 0, 1, 0xa1]);
}
