// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the links tell of the sockets they are over: a tap that keeps nothing, and an upper tester
//! that is dialled or is not there.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use sce_rust_runtime::test::SystemAdapter;
use wz_conformance_lt::adapter::{LinkEnd, LiveAdapter};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::fault::{Fault, HostError, Opening, Unmade};
use wz_conformance_lt::stream_link::Heard;
use wz_conformance_lt::tap::{Direction, Tap, TappedLink};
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

/// A tap that keeps nothing, and says so only once it is let.
struct FullWhenLet {
    asked: AtomicBool,
    lets: Mutex<Receiver<()>>,
}

impl Tap for FullWhenLet {
    fn octets(
        &self,
        link: &TappedLink,
        direction: Direction,
        at: Duration,
        octets: &[u8],
    ) -> io::Result<()> {
        self.asked.store(true, Ordering::SeqCst);
        let lets = self.lets.lock().expect("a tap that did not panic");
        lets.recv().expect("the test lets it");
        Full.octets(link, direction, at, octets)
    }
}

/// The tap refuses what the link read while the adapter goes: it is let once the adapter has shut
/// the link, after which nothing but the adapter's last look hears it.
#[test]
fn a_refusal_that_comes_as_the_adapter_goes_is_a_fault() {
    let (implementation, address) = listening();
    let (let_go, lets) = mpsc::channel();
    let tap = Arc::new(FullWhenLet {
        asked: AtomicBool::new(false),
        lets: Mutex::new(lets),
    });
    let mut adapter = LiveAdapter::new(environment(Some(tap.clone())));
    adapter
        .dial_tmp("ut", address, "TmpUpper", 8)
        .expect("the channel");
    let (mut peer, _) = implementation.accept().expect("the dial");
    peer.write_all(&[0]).expect("the first octet of a length");
    until("the read of it", || tap.asked.load(Ordering::SeqCst));
    let faults = adapter.faults();
    let going = thread::spawn(move || drop(adapter));
    assert_eq!(rest(&mut peer), []);
    let_go.send(()).expect("the tap waits");
    until("the end of the adapter", || going.is_finished());
    going.join().expect("the adapter goes");
    let refused = Fault::Untapped {
        port: "ut".to_string(),
        error: full(),
    };
    assert_eq!(*faults.lock().unwrap(), [refused]);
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
