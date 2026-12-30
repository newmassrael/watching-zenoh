// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's waits on Windows, one completion port: what ends a wait over the sockets the port
//! holds, and what each read of one leaves standing. A wait asked for [`LONG_US`] is ended by what
//! its test sent, wrote, dialled or let go of; one asked for no time is a look, which still takes
//! what the port has queued.

use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::io::Write as _;
use std::net::TcpStream;

use wz_host_test_support::stall::until;
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, PostedRead, SessionWake, WaitOn};
use wz_runtime_coop::stream_link::{StreamListen, StreamSocket};
use wz_runtime_coop::udp_link::{DatagramSocket, Received};
use wz_runtime_posix::host;

use super::named::{waits, LONG_US};

/// The IPv4 loopback, on a port the system picks.
const LOOPBACK: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// A listener on a loopback port the system picked, its port number and its entry, held by
/// `waits` and with an `AcceptEx` standing: the wait on it is quiet until a connection comes.
fn held_port(waits: &host::Waits) -> (host::TcpListener, u16, LinkWait) {
    let listener = host::TcpListener::bind(LOOPBACK).expect("a listener");
    let port = listener.local().port();
    let on = LinkWait::input(listener.input_wait().expect("a port names its socket"));
    waits.attach(on.on);
    assert_eq!(
        waits.wait_ready(&mut [on], 0),
        1,
        "CONTROL: the association marks the port for its first accept"
    );
    assert!(
        listener.accepted().expect("a sound listener").is_none(),
        "CONTROL: no connection came"
    );
    (listener, port, on)
}

/// A connection to the loopback `port`.
fn dialled(port: u16) -> TcpStream {
    TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("a connection")
}

/// The connection `listener`, held by `waits`, has waiting: one was dialled before the call. The
/// `AcceptEx` standing reads as complete only once a dequeue took its packet, so each look is one of
/// the port too.
fn taken(waits: &host::Waits, listener: &host::TcpListener) -> host::TcpSocket {
    let on = LinkWait::input(listener.input_wait().expect("a port names its socket"));
    until("the dialled connection", || {
        let face = listener.accepted().expect("a sound listener");
        if face.is_none() {
            waits.wait_ready(&mut [on], 0);
        }
        face
    })
}

/// A connection taken off `listener` and held by `waits`, its far end and its entry, marked for its
/// first read.
fn held_face(
    waits: &host::Waits,
    listener: &host::TcpListener,
    port: u16,
) -> (host::TcpSocket, TcpStream, LinkWait) {
    let far = dialled(port);
    let face = taken(waits, listener);
    let on = LinkWait::input(face.input_wait().expect("a stream names its socket"));
    waits.attach(on.on);
    assert_eq!(
        waits.wait_ready(&mut [on], 0),
        1,
        "CONTROL: the association marks the face for its first read"
    );
    (face, far, on)
}

/// [`held_face`], read once in the call so a receive of no bytes stands for it: the wait on it is
/// quiet until something comes.
fn quiet_face(
    waits: &host::Waits,
    listener: &host::TcpListener,
    port: u16,
) -> (host::TcpSocket, TcpStream, LinkWait) {
    let (mut face, far, on) = held_face(waits, listener, port);
    let mut buf = [0u8; 16];
    assert_eq!(
        face.try_read(&mut buf),
        Ok(None),
        "CONTROL: nothing was sent"
    );
    (face, far, on)
}

/// The read of `face`, held alone here, posted into `buf`.
///
/// # Safety
///
/// `StreamSocket::read_posted_by`'s contract for `buf`.
unsafe fn read_posted(
    face: &mut host::TcpSocket,
    buf: &mut [u8],
) -> Result<Option<usize>, host::NetError> {
    // SAFETY: the face is borrowed alone for the read, so no other right reads it.
    let right = unsafe { ReadRight::of_one_socket() };
    // SAFETY: the caller keeps the contract for `buf`.
    unsafe { face.read_posted_by(right, buf) }
}

fn datagram_socket() -> host::UdpSocket {
    host::UdpSocket::bind(LOOPBACK).expect("a datagram socket")
}

/// `socket`'s entry, held by `waits` and marked for its first read.
fn held_entry(waits: &host::Waits, socket: &host::UdpSocket) -> LinkWait {
    let on = LinkWait::input(socket.input_wait().expect("a socket names itself"));
    waits.attach(on.on);
    assert_eq!(
        waits.wait_ready(&mut [on], 0),
        1,
        "CONTROL: the association marks the socket for its first read"
    );
    on
}

/// [`held_entry`], read once in the call so a receive of no bytes stands for it: quiet until a
/// datagram comes.
fn quiet_entry(waits: &host::Waits, socket: &mut host::UdpSocket) -> LinkWait {
    let on = held_entry(waits, socket);
    let mut buf = [0u8; 16];
    assert_eq!(
        socket.try_recv(&mut buf),
        Ok(None),
        "CONTROL: nothing was sent"
    );
    on
}

/// A wake from another thread ends a wait over a quiet face and its port, is the one entry
/// answered, and is taken by that wait. Turned red by a wake that posts no packet to the port (the
/// wait runs on), or one the wait leaves ready (the look after it answers).
#[test]
fn a_wake_from_another_thread_ends_the_wait_and_is_taken() {
    let waits = waits(8);
    let (listener, port, port_on) = held_port(&waits);
    let (_face, _far, face_on) = quiet_face(&waits, &listener, port);
    let wake = waits
        .wake()
        .ok()
        .flatten()
        .expect("the system makes a port");
    let wake_on = LinkWait::input(wake.on());
    let mut set = [face_on, port_on, wake_on];
    assert!(set
        .iter()
        .all(|wait| matches!(wait.on, WaitOn::Socket(_) | WaitOn::Wake(_))));
    // SAFETY: the thread that takes the waker is joined before the wake is dropped.
    let waker = unsafe { wake.waker() };
    let waking = std::thread::spawn(move || waker.wake());
    let found = waits.wait_ready(&mut set, LONG_US);
    waking.join().expect("the waking thread");
    assert_eq!(found, 1);
    assert_eq!(set.first(), Some(&wake_on));
    assert_eq!(waits.wait_ready(&mut set, 0), 0, "the wake was taken");
}

/// A connection ends a wait on its port through the `AcceptEx` standing, is taken by the accept
/// that follows, and leaves the port quiet with the next one standing. Turned red by a listener
/// that keeps no `AcceptEx` standing (the wait runs on), or an accept that leaves the connection's
/// socket without the listener's context (its peer is not read).
#[test]
fn a_connection_ends_the_wait_on_its_port_and_is_taken() {
    let waits = waits(8);
    let (listener, port, port_on) = held_port(&waits);
    let dialing = std::thread::spawn(move || dialled(port));
    let found = waits.wait_ready(&mut [port_on], LONG_US);
    let far = dialing.join().expect("the dialing thread");
    assert_eq!(found, 1);
    let face = listener
        .accepted()
        .expect("a sound listener")
        .expect("the connection is taken at once");
    assert_eq!(
        face.ends().ip().expect("a stream over IP").1,
        far.local_addr().expect("the dialer's end"),
        "the taken socket knows its peer"
    );
    assert_eq!(
        waits.wait_ready(&mut [port_on], 0),
        0,
        "the port is quiet again"
    );
}

/// Bytes left after a read in the call that took part of them keep the face ready, and a read that
/// takes the last of them leaves it quiet: readiness is level, as a poll's was. Turned red by a
/// read that arms no receive after it (quiet never ends), or one that does not mark the face when
/// its receive completes in the call (the bytes left are not told).
#[test]
fn bytes_left_after_a_partial_read_keep_the_face_ready() {
    let waits = waits(8);
    let (listener, port, _port_on) = held_port(&waits);
    let (mut face, mut far, face_on) = quiet_face(&waits, &listener, port);
    far.write_all(b"0123456789").expect("a write");
    assert_eq!(waits.wait_ready(&mut [face_on], LONG_US), 1);
    let mut part = [0u8; 4];
    assert_eq!(face.try_read(&mut part), Ok(Some(4)));
    assert_eq!(waits.wait_ready(&mut [face_on], 0), 1, "six bytes are left");
    let mut rest = [0u8; 16];
    assert_eq!(face.try_read(&mut rest), Ok(Some(6)));
    assert_eq!(waits.wait_ready(&mut [face_on], 0), 0, "nothing is left");
}

/// An end that comes after the bytes were read ends a quiet wait, and stays told after the read
/// that says so, as a poll answers readable at an end. CONTROL: the face is quiet before the end.
/// Turned red by a read of the end that leaves no receive standing and marks nothing (the look
/// after it finds nothing).
#[test]
fn an_end_after_the_bytes_were_read_is_told_and_stays_told() {
    let waits = waits(8);
    let (listener, port, _port_on) = held_port(&waits);
    let (mut face, mut far, face_on) = quiet_face(&waits, &listener, port);
    far.write_all(b"bytes").expect("a write");
    assert_eq!(waits.wait_ready(&mut [face_on], LONG_US), 1);
    let mut buf = [0u8; 16];
    assert_eq!(face.try_read(&mut buf), Ok(Some(5)));
    assert_eq!(waits.wait_ready(&mut [face_on], 0), 0, "CONTROL: quiet");
    drop(far);
    assert_eq!(
        waits.wait_ready(&mut [face_on], LONG_US),
        1,
        "the end is told"
    );
    assert_eq!(face.try_read(&mut buf), Ok(Some(0)));
    assert_eq!(
        waits.wait_ready(&mut [face_on], 0),
        1,
        "the end stays told after its read"
    );
    assert_eq!(face.try_read(&mut buf), Ok(Some(0)));
}

/// A receive posted into the link's buffer stands until bytes come, ends the wait when they do,
/// and hands them over in that buffer. CONTROL: the read posts and finds nothing. Turned red by a
/// stream that reads in the call where a session holds it (`COMPLETES_INTO_BUFFER` false, or a read
/// that posts nothing), or a completion whose key the wait does not answer.
#[test]
fn a_posted_read_completes_into_the_links_buffer_and_ends_the_wait() {
    const { assert!(<host::TcpSocket as StreamSocket>::COMPLETES_INTO_BUFFER) };
    // Declared before the face, so it outlives a receive standing into it.
    let mut buf = [0u8; 64];
    let waits = waits(8);
    let (listener, port, _port_on) = held_port(&waits);
    let (mut face, mut far, face_on) = held_face(&waits, &listener, port);
    // SAFETY: the same buffer is handed again, untouched, and outlives the face.
    assert_eq!(
        unsafe { read_posted(&mut face, &mut buf) },
        Ok(None),
        "CONTROL"
    );
    assert_eq!(face.posted_read(), PostedRead::Pending);
    far.write_all(b"posted").expect("a write");
    assert_eq!(waits.wait_ready(&mut [face_on], LONG_US), 1);
    assert_eq!(face.posted_read(), PostedRead::Done);
    // SAFETY: as above.
    assert_eq!(unsafe { read_posted(&mut face, &mut buf) }, Ok(Some(6)));
    assert_eq!(buf.get(..6), Some(&b"posted"[..]));
}

/// A wait over more faces than one wait of event objects could name (64) answers the one face that
/// has input among them. Turned red by a wait set bounded at 64 sockets, past which the face is
/// only looked at (the wait answers every entry) or never named (the wait runs on).
#[test]
fn a_wait_over_more_than_sixty_four_faces_answers_the_one_with_input() {
    let waits = waits(81);
    let (listener, port, port_on) = held_port(&waits);
    let mut faces = Vec::new();
    let mut set = vec![port_on];
    for _ in 0..80 {
        let (face, far, on) = quiet_face(&waits, &listener, port);
        faces.push((face, far));
        set.push(on);
    }
    // Each association's mark was taken as its face was made: the set is quiet.
    assert_eq!(waits.wait_ready(&mut set, 0), 0, "CONTROL: quiet");
    let last = *set.last().expect("a face");
    let (_, far) = faces.last_mut().expect("a face");
    far.write_all(b"x").expect("a write");
    assert_eq!(waits.wait_ready(&mut set, LONG_US), 1);
    assert_eq!(set.first(), Some(&last));
}

/// A wait over a hundred quiet sockets and one a datagram came to answers that one alone, at its
/// front. CONTROL: the set alone is quiet. Turned red by a wait over a set bounded at 64 sockets,
/// which looks at the rest and answers all.
#[test]
fn a_wait_over_a_hundred_sockets_answers_the_one_a_datagram_came_to() {
    let waits = waits(101);
    let sender = datagram_socket();
    let mut sockets: Vec<host::UdpSocket> = (0..101).map(|_| datagram_socket()).collect();
    let mut set: Vec<LinkWait> = sockets.iter_mut().map(|s| quiet_entry(&waits, s)).collect();
    assert_eq!(waits.wait_ready(&mut set, 0), 0, "CONTROL: quiet");
    let last = sockets.last().expect("a socket");
    let last_on = LinkWait::input(last.input_wait().expect("a socket names itself"));
    sender.send_to(last.local(), b"wake").expect("a send");
    assert_eq!(waits.wait_ready(&mut set, LONG_US), 1);
    assert_eq!(set.first(), Some(&last_on));
}

/// A read in the call leaves a receive of no bytes standing that peeks: the wait after it is quiet
/// until a datagram comes, and a second datagram queued behind the one read keeps the socket
/// ready. Turned red by a receive of no bytes that takes the datagram it completes for (the read
/// after it finds nothing), or a read that arms nothing.
#[test]
fn a_read_in_the_call_leaves_a_receive_standing_that_peeks() {
    let waits = waits(8);
    let (a, mut b) = (datagram_socket(), datagram_socket());
    let on = quiet_entry(&waits, &mut b);
    assert_eq!(waits.wait_ready(&mut [on], 0), 0, "CONTROL: quiet");
    a.send_to(b.local(), b"one").expect("a send");
    a.send_to(b.local(), b"two").expect("a send");
    assert_eq!(waits.wait_ready(&mut [on], LONG_US), 1);
    let mut buf = [0u8; 16];
    assert_eq!(
        b.try_recv(&mut buf),
        Ok(Some(Received::whole(3, a.local())))
    );
    assert_eq!(buf.get(..3), Some(&b"one"[..]));
    assert_eq!(
        waits.wait_ready(&mut [on], LONG_US),
        1,
        "the second keeps it ready"
    );
    assert_eq!(
        b.try_recv(&mut buf),
        Ok(Some(Received::whole(3, a.local())))
    );
    assert_eq!(buf.get(..3), Some(&b"two"[..]));
    assert_eq!(waits.wait_ready(&mut [on], 0), 0, "nothing is left");
}

/// A receive posted into the link's buffer stands until a datagram comes, ends the wait when it
/// does, and hands it over in that buffer with its source; a datagram longer than the buffer is the
/// buffer's length, as a read in the call takes it. CONTROL: the receive posts and finds nothing.
/// Turned red by a socket that reads in the call where a session holds it, or a long datagram read
/// as a failed receive.
#[test]
fn a_posted_receive_completes_into_the_links_buffer_with_its_source() {
    const { assert!(<host::UdpSocket as DatagramSocket>::COMPLETES_INTO_BUFFER) };
    // Declared before the socket, so they outlive a receive standing into them.
    let mut buf = [0u8; 64];
    let mut small = [0u8; 4];
    let waits = waits(8);
    let (a, mut b) = (datagram_socket(), datagram_socket());
    let on = held_entry(&waits, &b);
    // SAFETY: the same buffer is handed again, untouched, and outlives the socket.
    assert_eq!(unsafe { b.recv_posted(&mut buf) }, Ok(None), "CONTROL");
    assert_eq!(b.posted_read(), PostedRead::Pending);
    a.send_to(b.local(), b"posted").expect("a send");
    assert_eq!(waits.wait_ready(&mut [on], LONG_US), 1);
    assert_eq!(b.posted_read(), PostedRead::Done);
    // SAFETY: as above.
    assert_eq!(
        unsafe { b.recv_posted(&mut buf) },
        Ok(Some(Received::whole(6, a.local())))
    );
    assert_eq!(buf.get(..6), Some(&b"posted"[..]));
    // SAFETY: as above, for the second buffer, no receive standing into the first.
    assert_eq!(unsafe { b.recv_posted(&mut small) }, Ok(None));
    a.send_to(b.local(), b"0123456789").expect("a send");
    assert_eq!(waits.wait_ready(&mut [on], LONG_US), 1);
    // SAFETY: as above.
    assert_eq!(
        unsafe { b.recv_posted(&mut small) },
        Ok(Some(Received::cut_to(4, a.local()))),
        "a long datagram completes cut to the buffer, and told so"
    );
    assert_eq!(&small, b"0123");
}

/// A posted receive that hands a datagram over keeps its socket ready, though nothing stands for
/// it then: the look after answers, and once the read after it has posted again the socket is
/// quiet. Turned red by a read that forgets the key of the socket it took a datagram of (the look
/// after it finds nothing ready and nothing standing to end a wait).
#[test]
fn a_posted_receive_that_took_a_datagram_keeps_its_socket_ready() {
    // Declared before the socket, so it outlives a receive standing into it.
    let mut buf = [0u8; 64];
    let waits = waits(8);
    let (a, mut b) = (datagram_socket(), datagram_socket());
    let on = held_entry(&waits, &b);
    // SAFETY: the same buffer is handed again, untouched, and outlives the socket.
    assert_eq!(unsafe { b.recv_posted(&mut buf) }, Ok(None), "CONTROL");
    a.send_to(b.local(), b"one").expect("a send");
    assert_eq!(waits.wait_ready(&mut [on], LONG_US), 1);
    // SAFETY: as above.
    assert_eq!(
        unsafe { b.recv_posted(&mut buf) },
        Ok(Some(Received::whole(3, a.local())))
    );
    assert_eq!(
        waits.wait_ready(&mut [on], 0),
        1,
        "kept ready after the datagram"
    );
    // SAFETY: as above.
    assert_eq!(unsafe { b.recv_posted(&mut buf) }, Ok(None), "posted again");
    assert_eq!(
        waits.wait_ready(&mut [on], 0),
        0,
        "quiet with a receive standing"
    );
}

/// A socket dropped with the receive of no bytes its read in the call left standing, on a port no
/// other thread dequeues, returns: its drop takes the cancelled receive off the port itself, and
/// the port answers for the next socket it holds. Turned red by a drop that waits for the
/// receive's status without dequeuing the port, which the system may write only as the packet is
/// dequeued (the drop never returns).
#[test]
fn a_socket_dropped_with_a_receive_standing_returns() {
    let waits = waits(8);
    let mut socket = datagram_socket();
    quiet_entry(&waits, &mut socket);
    drop(socket);
    let (a, mut next) = (datagram_socket(), datagram_socket());
    let on = quiet_entry(&waits, &mut next);
    a.send_to(next.local(), b"next").expect("a send");
    assert_eq!(waits.wait_ready(&mut [on], LONG_US), 1);
}

/// A socket no session's waits can hold (none of this crate's) is looked at: the wait ends within
/// the look and answers it, as the step after reads every link. Turned red by an entry the port
/// cannot tell of that leaves the wait to its whole bound.
#[test]
fn a_socket_the_port_cannot_hold_is_looked_at() {
    let mut set = [LinkWait::input(WaitOn::Socket(0x7fff_fff0))];
    assert_eq!(waits(8).wait_ready(&mut set, LONG_US), 1);
}

/// A handle of another stack's beside a held socket is the bounded look: the wait ends within it
/// and answers that handle alone. Turned red by a wait that sleeps its whole bound past an entry
/// the port cannot tell of, or one that answers the quiet socket too.
#[test]
fn a_handle_of_another_stack_is_the_bounded_look_and_answered_alone() {
    let waits = waits(8);
    let mut socket = datagram_socket();
    let on = quiet_entry(&waits, &mut socket);
    let elsewhere = LinkWait::input(WaitOn::AppLink(7));
    let mut set = [on, elsewhere];
    assert_eq!(waits.wait_ready(&mut set, LONG_US), 1);
    assert_eq!(set.first(), Some(&elsewhere));
}
