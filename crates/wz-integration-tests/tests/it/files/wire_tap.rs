// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A loopback relay between a client and the wz peer that reads the TCP framing of the zenoh
//! transport (each batch a 2-byte little-endian length, then the batch), so a leg can hold what
//! crossed the wire in each direction: the length of every batch, and how many batches open with
//! a FRAGMENT message. A leg proves a message was fragmented that way, from the bytes both ends
//! exchanged and not from either end's internals: a receiver accepts an unfragmented frame larger
//! than the batch it negotiated, so a delivery alone cannot tell the two apart.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::Duration;

/// The transport message id of a FRAGMENT (`zenoh-protocol` `transport::id::FRAGMENT`), in the
/// low five bits of a message's header.
const FRAGMENT: u8 = 0x06;
const MESSAGE_ID: u8 = 0x1f;

/// What crossed the wire in one direction.
#[derive(Clone, Debug, Default)]
pub(super) struct Batches {
    /// The length of each batch, in the order they crossed.
    pub(super) lengths: Vec<usize>,
    /// How many batches open with a FRAGMENT message.
    pub(super) fragments: usize,
}

/// A relay listening on a free port of loopback, forwarding every connection made to it to the
/// wz peer.
pub(super) struct WireTap {
    listen: SocketAddr,
    toward_peer: Arc<Mutex<Batches>>,
    toward_client: Arc<Mutex<Batches>>,
    stop: Arc<AtomicBool>,
}

impl WireTap {
    /// The endpoint a client dials to reach the peer through the tap.
    pub(super) fn endpoint(&self) -> String {
        format!("tcp/{}", self.listen)
    }

    /// What the clients sent the peer so far.
    pub(super) fn toward_peer(&self) -> Batches {
        self.toward_peer.lock().unwrap().clone()
    }

    /// What the peer sent the clients so far.
    pub(super) fn toward_client(&self) -> Batches {
        self.toward_client.lock().unwrap().clone()
    }
}

impl Drop for WireTap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A tap in front of the peer listening at `peer` (a `tcp/<address>` endpoint).
pub(super) fn wire_tap(peer: &str) -> WireTap {
    let peer: SocketAddr = peer
        .strip_prefix("tcp/")
        .and_then(|address| address.parse().ok())
        .expect("the peer listens at a tcp/<address> endpoint");
    let listener = TcpListener::bind("127.0.0.1:0").expect("the tap binds on loopback");
    // Polled, so the accept loop sees the tap dropped and ends.
    listener
        .set_nonblocking(true)
        .expect("the tap's listener polls");
    let tap = WireTap {
        listen: listener.local_addr().expect("the tap's address"),
        toward_peer: Arc::default(),
        toward_client: Arc::default(),
        stop: Arc::default(),
    };
    let (toward_peer, toward_client, stop) = (
        tap.toward_peer.clone(),
        tap.toward_client.clone(),
        tap.stop.clone(),
    );
    spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            let Ok((client, _)) = listener.accept() else {
                sleep(Duration::from_millis(10));
                continue;
            };
            client
                .set_nonblocking(false)
                .expect("a relayed connection blocks");
            let Ok(server) = TcpStream::connect(peer) else {
                continue;
            };
            let (client_in, server_in) = (
                client.try_clone().expect("a second handle on the client"),
                server.try_clone().expect("a second handle on the peer"),
            );
            let (up, down) = (toward_peer.clone(), toward_client.clone());
            spawn(move || relay(client_in, server, &up));
            spawn(move || relay(server_in, client, &down));
        }
    });
    tap
}

/// Forward batch by batch from `from` to `to`, noting each in `seen`, until either end closes.
fn relay(mut from: TcpStream, mut to: TcpStream, seen: &Mutex<Batches>) {
    let mut length = [0_u8; 2];
    while from.read_exact(&mut length).is_ok() {
        let mut batch = vec![0_u8; usize::from(u16::from_le_bytes(length))];
        if from.read_exact(&mut batch).is_err() {
            break;
        }
        {
            let mut seen = seen.lock().unwrap();
            seen.lengths.push(batch.len());
            if batch
                .first()
                .is_some_and(|header| header & MESSAGE_ID == FRAGMENT)
            {
                seen.fragments += 1;
            }
        }
        if to
            .write_all(&length)
            .and_then(|()| to.write_all(&batch))
            .is_err()
        {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}

/// The tap forwards each batch whole in both directions and counts those that open with a
/// FRAGMENT message, whatever its flags, and nothing else.
#[test]
fn the_tap_forwards_each_batch_and_counts_the_fragments() {
    let peer = TcpListener::bind("127.0.0.1:0").expect("a stand-in peer binds");
    let tap = wire_tap(&format!("tcp/{}", peer.local_addr().unwrap()));
    let mut client = TcpStream::connect(tap.listen).expect("the client dials the tap");
    let (mut served, _) = peer.accept().expect("the tap dials the peer");
    // A FRAGMENT with its reliable and more flags (0x06 | 0x20 | 0x40), then a FRAME (0x05).
    let sent: [&[u8]; 2] = [&[0x66, 1, 2, 3], &[0x05, 9]];
    for batch in sent {
        let length = u16::try_from(batch.len()).unwrap().to_le_bytes();
        client.write_all(&length).unwrap();
        client.write_all(batch).unwrap();
    }
    let mut received = [0_u8; 10];
    served.read_exact(&mut received).unwrap();
    assert_eq!(received, [4, 0, 0x66, 1, 2, 3, 2, 0, 0x05, 9]);
    served.write_all(&[1, 0, 0x26]).unwrap();
    let mut back = [0_u8; 3];
    client.read_exact(&mut back).unwrap();
    assert_eq!(back, [1, 0, 0x26]);
    let up = tap.toward_peer();
    assert_eq!((up.lengths, up.fragments), (vec![4, 2], 1));
    let down = tap.toward_client();
    assert_eq!((down.lengths, down.fragments), (vec![1], 1));
}
