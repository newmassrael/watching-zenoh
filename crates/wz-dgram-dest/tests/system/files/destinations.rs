// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the host tells with a datagram: where it was sent, the interface it arrived on, and
//! whether the buffer cut it. Over the loopback address, which needs no multicast route; each
//! receive waits in the host for a datagram already sent.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

#[cfg(any(target_os = "linux", target_os = "android"))]
use wz_dgram_dest::Arrival;
use wz_dgram_dest::{ask_destination, RawSocket, Receiver, CONTROL_WORDS};

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// The socket as this crate names it.
fn raw(socket: &UdpSocket) -> RawSocket {
    #[cfg(unix)]
    {
        std::os::fd::AsRawFd::as_raw_fd(socket)
    }
    #[cfg(windows)]
    {
        std::os::windows::io::AsRawSocket::as_raw_socket(socket) as RawSocket
    }
}

/// A socket that reads its datagrams' destinations and blocks until one is queued, what reads it,
/// and a socket connected to it.
fn pair() -> (UdpSocket, Receiver, UdpSocket) {
    let read = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a reading socket");
    let receiver = ask_destination(raw(&read), false).expect("the destination asked");
    let write = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a sending socket");
    write
        .connect(read.local_addr().expect("its address"))
        .expect("its peer named");
    (read, receiver, write)
}

/// A datagram is read with the address it was sent to and the interface it arrived on; a control
/// buffer too small for that message has the host cut the messages short, and the destination is
/// then none, never a part of one. Red when a receive reads a destination out of messages the host
/// cut short, or reads none from whole ones.
#[test]
fn a_datagram_is_read_with_its_destination_and_a_cut_message_gives_none() {
    // Each receive ends: `write` sent it the one datagram it takes, on the loopback address, before it.
    let (read, receiver, write) = pair();
    let mut buf = [0u8; 16];
    let mut take = |control: &mut [u64]| {
        write.send(b"where").expect("sent");
        receiver
            .recv_within(raw(&read), &mut buf, true, control)
            .expect("a receive")
            .expect("the datagram sent before it")
    };
    let whole = take(&mut [0u64; CONTROL_WORDS]);
    assert_eq!((whole.len, whole.cut), (5, false));
    assert_eq!(whole.from, write.local_addr().expect("its address"));
    assert_eq!(whole.to, Some(HERE));
    assert!(whole.interface.is_some(), "the interface it arrived on");
    let cut = take(&mut [0u64; 1]);
    assert_eq!((cut.len, cut.cut), (5, false), "the bytes are whole");
    assert_eq!((cut.to, cut.interface), (None, None), "no destination");
}

/// A datagram longer than the buffer is read as the buffer's length and told cut; one as long as
/// the buffer is whole. Red when the cut is read from anything but what the host says of it
/// (`MSG_TRUNC` in the header's flags, `WSAEMSGSIZE` on Windows), or not read.
#[test]
fn a_datagram_longer_than_the_buffer_is_told_cut() {
    // Each receive ends: `write` sent both datagrams on the loopback address before the first.
    let (read, receiver, write) = pair();
    write.send(b"where").expect("sent");
    write.send(b"who").expect("sent");
    let mut buf = [0u8; 3];
    let mut take = || {
        receiver
            .recv(raw(&read), &mut buf, true)
            .expect("a datagram longer than the buffer is no failed receive")
            .expect("a datagram sent before it")
    };
    let long = take();
    assert_eq!(
        (long.len, long.cut),
        (3, true),
        "cut to the buffer, and told so"
    );
    #[cfg(unix)]
    assert_eq!(long.to, Some(HERE), "its destination is told all the same");
    let fits = take();
    assert_eq!(
        (fits.len, fits.cut),
        (3, false),
        "as long as the buffer, whole"
    );
}

/// One receive takes every datagram queued, up to its slots, each in its own slot in the order
/// sent, with its source, its destination where the control buffers ask it and none where they do
/// not, and one longer than its slot told cut; with nothing queued it takes none and does not wait.
/// Red when a burst writes two datagrams into one slot, reads them out of order, loses the cut, or
/// reads a destination with no control.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn a_burst_takes_each_queued_datagram_into_its_own_slot() {
    // Each receive that waits ends: `write` sent its datagrams on the loopback address before it.
    let (read, receiver, write) = pair();
    let socket = raw(&read);
    let sent: [&[u8]; 3] = [b"one", b"two!", b"three"];
    let send = |datagrams: &[&[u8]]| {
        for datagram in datagrams {
            write.send(datagram).expect("sent");
        }
    };
    let mut buf = [0u8; 4 * 4];
    let mut got: Vec<(usize, Arrival)> = Vec::new();
    assert_eq!(
        receiver.recv_burst::<4, CONTROL_WORDS>(socket, &mut buf, 4, false, |i, arrival| {
            got.push((i, arrival))
        }),
        Ok(0),
        "CONTROL: nothing queued, nothing taken"
    );
    assert!(got.is_empty(), "CONTROL: none told");
    send(&sent);
    let taken = receiver
        .recv_burst::<4, CONTROL_WORDS>(socket, &mut buf, 4, true, |i, arrival| {
            got.push((i, arrival))
        })
        .expect("a burst");
    assert_eq!(taken, 3, "the three queued");
    assert_eq!(got.len(), 3, "each told once");
    let from = write.local_addr().expect("its address");
    for (i, ((slot, arrival), datagram)) in got.iter().zip(sent).enumerate() {
        let cut = datagram.len() > 4;
        let len = datagram.len().min(4);
        assert_eq!(*slot, i, "told in the order taken");
        assert_eq!((arrival.len, arrival.cut), (len, cut), "datagram {i}");
        assert_eq!(arrival.from, from);
        assert_eq!(arrival.to, Some(HERE));
        assert_eq!(&buf[i * 4..i * 4 + len], &datagram[..len], "slot {i}");
    }
    send(&sent[..2]);
    let mut untold = Vec::new();
    let taken = receiver
        .recv_burst::<4, 0>(socket, &mut buf, 4, true, |_, arrival| untold.push(arrival))
        .expect("a burst");
    assert_eq!(taken, 2);
    assert_eq!(untold.len(), 2);
    assert!(untold.iter().all(|arrival| arrival.to.is_none()));
    assert_eq!(&buf[..3], b"one");
    assert_eq!(&buf[4..8], b"two!");
}
