// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one record of the channel costs: 1 KB written on one end and read on the other, sealed and
//! opened, over a pipe in memory, so no system call is in the figure.
//!
//! `record_cost [ROUNDS]` sends `ROUNDS` records (100,000 when not given) over one session and prints
//! the nanoseconds per record. The handshake is made before the clock starts; a count of
//! instructions taken from outside (`perf stat -e instructions:u`) holds it too, so the cost of a
//! record is the difference of two runs over the difference of their rounds.
//!
//! It fails on no threshold: a wall-clock figure on a shared machine is not a verdict by itself. A
//! comparison runs the before and after programs alternately on one idle machine.

use std::cell::RefCell;
use std::hint::black_box;
use std::time::Instant;

use wz_tls_mbedtls::channel::{start, Identity, Io, Role, Session, Step, Transport};

const RECORD: usize = 1024;

/// One direction of the pipe: the bytes written and how many of them are read.
#[derive(Default)]
struct Pipe(RefCell<(Vec<u8>, usize)>);

struct End<'a> {
    out: &'a Pipe,
    inn: &'a Pipe,
}

impl Transport for End<'_> {
    fn send(&self, buf: &[u8]) -> Io {
        self.out.0.borrow_mut().0.extend_from_slice(buf);
        Io::Done(buf.len())
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        let (bytes, at) = &mut *self.inn.0.borrow_mut();
        let n = buf.len().min(bytes.len() - *at);
        if n == 0 {
            return Io::WouldBlock;
        }
        buf[..n].copy_from_slice(&bytes[*at..*at + n]);
        *at += n;
        if *at == bytes.len() {
            bytes.clear();
            *at = 0;
        }
        Io::Done(n)
    }
}

fn main() {
    // `cargo bench` hands a program of its own harness `--bench`.
    let rounds: usize = std::env::args()
        .skip(1)
        .find(|arg| arg != "--bench")
        .map_or(100_000, |arg| arg.parse().expect("ROUNDS is a number"));

    start(vec![0u8; 512 << 10].leak()).expect("the library starts on its arena");
    let client_id = Identity::generate(c"CN=wz-client").expect("the client's identity");
    let server_id = Identity::generate(c"CN=wz-server").expect("the server's identity");
    let (to_server, to_client) = (Pipe::default(), Pipe::default());
    let client_end = End {
        out: &to_server,
        inn: &to_client,
    };
    let server_end = End {
        out: &to_client,
        inn: &to_server,
    };
    let mut client = Session::<End<'_>>::open(Role::Client, &client_id).expect("a client session");
    let mut server = Session::<End<'_>>::open(Role::Server, &server_id).expect("a server session");
    let (mut client_done, mut server_done) = (false, false);
    while !(client_done && server_done) {
        client_done = client_done
            || client
                .handshake(&client_end)
                .expect("the client's handshake")
                == Step::Done(());
        server_done = server_done
            || server
                .handshake(&server_end)
                .expect("the server's handshake")
                == Step::Done(());
    }

    let text = [0x5au8; RECORD];
    let mut got = [0u8; RECORD];
    let clock = Instant::now();
    for _ in 0..rounds {
        assert_eq!(
            client.write(&client_end, black_box(&text)),
            Ok(Step::Done(RECORD))
        );
        let mut at = 0;
        while at < RECORD {
            match server.read(&server_end, &mut got[at..]).expect("a read") {
                Step::Done(n) => at += n,
                Step::Wait(want) => panic!("the record is all there, yet the read waits: {want:?}"),
            }
        }
        black_box(&got);
    }
    let spent = clock.elapsed();
    assert_eq!(got, text);
    println!(
        "a record of {RECORD} bytes, sealed and opened: {:.0} ns over {rounds} rounds",
        spent.as_nanos() as f64 / rounds.max(1) as f64
    );
}
