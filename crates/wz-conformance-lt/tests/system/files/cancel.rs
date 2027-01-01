// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a cancel ends: a wait of a thread, the two halves of a split, a read and a write of a
//! socket that wait on the other end, and the run's wait for an input.
//!
//! No clock and no tick ends any of these waits, and the other end neither closes nor goes on, so
//! each end is the cancel's.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::thread;

use sce_rust_runtime::test::{Instant, SystemAdapter};
use socket2::SockRef;
use wz_conformance_lt::adapter::LinkEnd;
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::stream_link::{Arrival, Heard, LinkEvent, Split, WriteRefused};
use wz_conformance_lt::tap::Direction;
use wz_host_test_support::stall::until;

use crate::world::{
    batch, closed, environment, linked, listening, octets, rest, started, Kept, FOR_EVER, KEY,
};

#[test]
fn a_wait_ends_by_the_cancel_and_not_by_its_time() {
    let cancel = Cancel::default();
    let waiting = {
        let cancel = cancel.clone();
        thread::spawn(move || cancel.wait(FOR_EVER))
    };
    cancel.cancel();
    until("the end of the wait", || waiting.is_finished());
    assert!(waiting.join().expect("the waiter"));
}

#[test]
fn a_cancel_ends_a_split_that_waits_and_closes_the_link() {
    let cancel = Cancel::default();
    let (mut link, _heard, mut peer) = linked(Arc::new(Kept::default()), &cancel);
    let split = Split {
        first_octets: 2,
        gap: FOR_EVER,
    };
    let writing = thread::spawn(move || link.write(&batch(&[1, 2, 3]), Some(split)));
    let mut first = [0u8; 2];
    peer.read_exact(&mut first).expect("the first write");
    cancel.cancel();
    until("the end of the write", || writing.is_finished());
    let written = writing.join().expect("the writer");
    assert_eq!(written, Err(WriteRefused::Cancelled));
    assert_eq!(rest(&mut peer), []);
}

/// The peer sends the first octet of a length and no more: the reader has read it, as the tap says,
/// and asks for the next.
#[test]
fn a_cancel_ends_a_read_that_waits_inside_a_message() {
    let cancel = Cancel::default();
    let kept = Arc::new(Kept::default());
    let (_link, heard, mut peer) = linked(kept.clone(), &cancel);
    peer.write_all(&[3]).expect("the first octet of a length");
    until("the read of the first octet", || !kept.told().is_empty());
    assert_eq!(heard.try_recv(), Err(TryRecvError::Empty));
    cancel.cancel();
    let ended = until("the end of the read", || heard.try_recv().ok());
    let Heard::Link(Arrival {
        key: KEY, event, ..
    }) = ended
    else {
        panic!("{ended:?} is no arrival of the link");
    };
    assert!(matches!(event, LinkEvent::Closed { .. }), "{event:?}");
}

/// The socket refuses the write because the cancel shut it, which is no failure of the link.
#[test]
fn a_write_on_a_cancelled_link_is_refused_as_cancelled() {
    let cancel = Cancel::default();
    let (mut link, _heard, mut peer) = linked(Arc::new(Kept::default()), &cancel);
    cancel.cancel();
    assert_eq!(link.write(&batch(&[1]), None), Err(WriteRefused::Cancelled));
    assert_eq!(rest(&mut peer), []);
}

/// The message is far larger than what the two sockets hold, and the upper tester takes one octet
/// of it: the run is in the write. The tap is told of what left and no more.
#[test]
fn a_cancel_ends_a_write_that_waits_for_the_other_end() {
    const HELD: usize = 16 * 1024;
    const MAX: u32 = 1 << 20;
    let (upper, address) = listening();
    // The accepted socket has the listener's bound.
    SockRef::from(&upper)
        .set_recv_buffer_size(HELD)
        .expect("a bound on what waits to be read");
    let lower = TcpStream::connect(address).expect("the dial");
    SockRef::from(&lower)
        .set_send_buffer_size(HELD)
        .expect("a bound on what waits to be sent");
    let (mut peer, _) = upper.accept().expect("the dial");

    let kept = Arc::new(Kept::default());
    let environment = environment(Some(kept.clone()));
    let cancel = environment.cancel.clone();
    let mut adapter = started(environment);
    adapter
        .tmp("ut", lower, "TmpUpper", MAX)
        .expect("the channel");
    let message = vec![0x5a; MAX as usize];
    let mut frame = MAX.to_be_bytes().to_vec();
    frame.extend_from_slice(&message);
    let sending = thread::spawn(move || {
        let sent = adapter.send("ut", &octets("TmpLower", &message), 0);
        (sent, adapter)
    });
    let mut sent = vec![0u8];
    peer.read_exact(&mut sent).expect("the write has begun");
    cancel.cancel();
    until("the end of the send", || sending.is_finished());
    let (carried, mut adapter) = sending.join().expect("the run");

    assert_eq!(carried, Ok(()), "what the cancel cut short is no failure");
    assert_eq!(adapter.next_input(None), Ok(None));
    assert_eq!(closed(adapter), Ok(()));
    sent.extend(rest(&mut peer));
    assert!(sent.len() < frame.len(), "all {} octets left", sent.len());
    assert!(frame.starts_with(&sent));
    assert!(kept.told() == [(Direction::ToImplementation, sent)]);
}

/// The other end of the link neither reads nor closes, so the cancel ends the link's reading too.
#[test]
fn a_cancel_ends_the_wait_for_an_input_and_what_follows_it() {
    let (implementation, address) = listening();
    let environment = environment(None);
    let cancel = environment.cancel.clone();
    let mut adapter = started(environment);
    let end = LinkEnd::Dial {
        to: address,
        from: None,
    };
    adapter
        .link("link", end, "StreamBatch", None)
        .expect("the link");
    let first = adapter.send("link", &octets("StreamBatch", &batch(&[1])), 0);
    assert_eq!(first, Ok(()));
    let (mut peer, _) = implementation.accept().expect("the dial");
    let waiting = thread::spawn(move || (adapter.next_input(None), adapter));
    cancel.cancel();
    until("the end of the wait", || waiting.is_finished());
    let (answered, mut adapter) = waiting.join().expect("the run");
    assert_eq!(answered, Ok(None));
    let due = adapter.take_inputs_due(Instant::MAX);
    assert!(due.expect("no failure").is_empty());
    let second = adapter.send("link", &octets("StreamBatch", &batch(&[2])), 0);
    assert_eq!(second, Ok(()));
    assert_eq!(
        rest(&mut peer),
        batch(&[1]),
        "nothing is sent after the cancel"
    );
    assert_eq!(adapter.crossings().lock().unwrap().len(), 1);
    assert_eq!(closed(adapter), Ok(()));
}
