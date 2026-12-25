// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The kernel's table of the sockets says which octets a program has received and not read.

use std::fs::read_to_string;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use wz_integration_tests::tcp_queues::{Held, TABLE};

#[test]
fn octets_a_program_has_not_read_are_counted_until_it_reads_them() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut writer = TcpStream::connect(address).expect("the socket listens");
    let (mut reader, _) = listener.accept().expect("the connection");
    let (from, to) = (
        writer.local_addr().expect("the writer's end"),
        reader.local_addr().expect("the reader's end"),
    );
    let unread = || {
        let table = read_to_string(TABLE).expect("the table of the sockets");
        Held::of(&table, from, to).unread
    };

    writer.write_all(&[7; 5]).expect("five octets");
    // A peek returns once octets have arrived and leaves them unread; one write of five octets on
    // a loopback link arrives as one segment.
    let mut octets = [0; 5];
    assert_eq!(reader.peek(&mut octets).expect("octets"), 5);
    assert_eq!(unread(), Some(5));

    reader.read_exact(&mut octets).expect("the five octets");
    assert_eq!(unread(), Some(0));
}
