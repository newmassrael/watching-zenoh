// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's TCP as this crate dials, listens on and carries it, read back from the kernel and
//! from the far end of a loopback connection.

use core::ffi::c_int;
use core::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};

use wz_host_test_support::stall::until;
#[cfg(unix)]
use wz_runtime_coop::erased_socket::OneStream;
#[cfg(unix)]
use wz_runtime_coop::link_body::LinkBody;
#[cfg(unix)]
use wz_runtime_coop::link_storage::TxRegion;
#[cfg(all(unix, feature = "ws"))]
use wz_runtime_coop::session_drive::LinkWait;
use wz_runtime_coop::session_drive::LinkWaits;
#[cfg(unix)]
use wz_runtime_coop::session_drive::SessionDatagramLink;
#[cfg(any(feature = "stream-socket-buffers", target_os = "linux"))]
use wz_runtime_coop::stream_link::DialPeer;
#[cfg(any(all(unix, feature = "ws"), target_os = "linux"))]
use wz_runtime_coop::stream_link::StreamFlow;
use wz_runtime_coop::stream_link::{StreamDial, StreamListen, StreamSocket, WriteWake};
#[cfg(any(all(unix, feature = "ws"), target_os = "linux"))]
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
use wz_session_core::locator_grammar::StreamBuffers;
use wz_session_core::policy::TcpKeepalive;
#[cfg(unix)]
use wz_session_core::policy_binding::PolicyValue;
#[cfg(any(all(unix, feature = "ws"), target_os = "linux"))]
use wz_session_core::reliability::Reliability;
#[cfg(any(feature = "stream-socket-buffers", target_os = "linux"))]
use wz_session_core::transport_refusal::LinkOpenError;

use wz_runtime_posix::host;

use super::named::{codes, option, raw, sys, waits, Socket, LONG_US};

const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// `port` on the IPv4 loopback.
fn at(port: u16) -> SocketAddr {
    SocketAddr::from((LOOPBACK, port))
}

/// A connection: this crate's socket, and the far end as std accepted it.
fn pair() -> (host::TcpSocket, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let port = listener.local_addr().expect("its port").port();
    let near = host::TcpSocket::connect(at(port)).expect("a connection");
    let (far, _) = listener.accept().expect("the far end");
    (near, far)
}

/// A connection std makes to the loopback `port`.
fn std_connect(port: u16) -> TcpStream {
    TcpStream::connect(("127.0.0.1", port)).expect("a connection")
}

/// A listener on a port the kernel picked, and that port.
fn listening() -> (host::TcpListener, u16) {
    let listener = host::TcpListener::bind(at(0)).expect("a listener");
    let local = listener.local();
    assert_eq!(local.ip(), LOOPBACK);
    assert_ne!(local.port(), 0, "the kernel's choice is read back");
    (listener, local.port())
}

/// The connection `listener` has waiting: one was dialled before the call, and the kernel hands
/// it over once its handshake ends.
fn accepted(listener: &host::TcpListener) -> host::TcpSocket {
    until("a dialled connection", || {
        listener.accepted().expect("a sound listener")
    })
}

/// This end's address and the peer's, of a stream over IP.
fn ip_ends(stream: &host::TcpSocket) -> (SocketAddr, SocketAddr) {
    stream.ends().ip().expect("a stream over IP")
}

/// Read until `want` bytes have come. Each wait ends: the far end wrote them, or ended its stream.
fn read_exactly(socket: &mut host::TcpSocket, want: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 64];
    while out.len() < want {
        socket.wait_readable(-1);
        if let Some(n) = socket.try_read(&mut buf).expect("no error") {
            assert_ne!(n, 0, "the stream ended early");
            out.extend_from_slice(&buf[..n]);
        }
    }
    out
}

/// Write to `near`, whose peer reads nothing, until it takes no byte, names no room and `sees` it
/// so too: how many bytes it took. Both stacks hold a bounded number, so it comes; bytes one of
/// them moved on after a refused write are why it writes again.
fn filled(near: &host::TcpSocket, mut sees: impl FnMut() -> bool) -> usize {
    let chunk = [0x5au8; 1024];
    let mut written = 0usize;
    until("a stream with no room", || {
        while let n @ 1.. = near.write(&chunk).expect("a write to a sound stream") {
            written += n;
            assert!(
                written < 256 << 20,
                "the stream took {written} bytes and never filled"
            );
        }
        !near.wait_writable(0).0 && sees()
    });
    written
}

/// Whether `fd` is non-blocking.
#[cfg(unix)]
fn non_blocking(fd: c_int) -> bool {
    // SAFETY: plain system call with value arguments.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    assert!(flags >= 0, "the kernel reads the flags back");
    flags & libc::O_NONBLOCK != 0
}

/// The socket buffer `name` (`SO_SNDBUF`, `SO_RCVBUF`) the system reports of `socket`.
fn buffer(socket: Socket, name: c_int) -> c_int {
    option(socket, sys::SOL_SOCKET, name)
}

/// Whether `TCP_NODELAY` is on for `socket`: any value but 0, as Darwin reads the option back as
/// the flag's own bit where Linux reads 1.
fn nodelay(socket: Socket) -> bool {
    option(socket, sys::IPPROTO_TCP, sys::TCP_NODELAY) != 0
}

/// Whether `SO_KEEPALIVE` is on for `socket`: any value but 0, as for `nodelay`.
fn kept_alive(socket: Socket) -> bool {
    option(socket, sys::SOL_SOCKET, sys::SO_KEEPALIVE) != 0
}

/// Set the socket buffer `option` (`SO_SNDBUF`, `SO_RCVBUF`) of `socket` to `bytes`.
#[cfg(any(unix, feature = "stream-socket-buffers"))]
fn set_buffer(socket: Socket, option: c_int, bytes: c_int) {
    // SAFETY: `bytes` is a live `c_int` and the length passed is its size.
    let rc = unsafe {
        sys::setsockopt(
            socket,
            sys::SOL_SOCKET,
            option,
            (&bytes as *const c_int).cast(),
            core::mem::size_of::<c_int>() as _,
        )
    };
    assert_eq!(rc, 0, "the system takes a buffer size");
}

/// What the system reports of a socket of its own, made by nothing of this crate, whose buffer
/// `name` was asked to hold `bytes`.
#[cfg(feature = "stream-socket-buffers")]
fn reported_of(name: c_int, bytes: c_int) -> c_int {
    #[cfg(unix)]
    use std::os::fd::AsRawFd as _;
    #[cfg(windows)]
    use std::os::windows::io::AsRawSocket as _;

    let plain = TcpListener::bind("127.0.0.1:0").expect("a socket of the system's own");
    #[cfg(unix)]
    let socket = plain.as_raw_fd();
    #[cfg(windows)]
    let socket = Socket::try_from(plain.as_raw_socket()).expect("a socket's number");
    set_buffer(socket, name, bytes);
    buffer(socket, name)
}

/// What the kernel says of the TCP socket `socket`; `None` for a descriptor that is not one.
#[cfg(target_os = "linux")]
fn tcp_info(socket: c_int) -> Option<libc::tcp_info> {
    // SAFETY: every field of a `tcp_info` is an integer, of which zero is a value.
    let mut info: libc::tcp_info = unsafe { core::mem::zeroed() };
    let mut len = core::mem::size_of::<libc::tcp_info>() as libc::socklen_t;
    // SAFETY: `info` and `len` are live and writable, and `len` is `info`'s size.
    let rc = unsafe {
        libc::getsockopt(
            socket,
            libc::IPPROTO_TCP,
            libc::TCP_INFO,
            (&mut info as *mut libc::tcp_info).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(info)
}

/// A loopback port that refuses every connect for as long as the value lives: this end's port
/// of a connection held open, its listener gone. The connection holds the number, so no other
/// `bind(:0)` is handed it, and no socket listens on it, so a SYN from any other end matches
/// none and is answered with a reset on every host. A socket bound and never listening, which
/// Linux answers so too, is no such port on macOS: XNU drops a SYN that finds a socket in the
/// CLOSED state without a reset, as 4.4BSD did (`bsd/netinet/tcp_input.c` @
/// `if (tp->t_state == TCPS_CLOSED) {`), and a connect to it waits out the kernel's time for
/// an answer.
struct RefusingPort {
    _held: (host::TcpSocket, TcpStream),
    port: u16,
}

impl RefusingPort {
    fn hold() -> Self {
        let held = pair();
        let port = ip_ends(&held.0).0.port();
        Self { _held: held, port }
    }
}

/// A loopback port that answers no SYN for as long as the value lives, as a host that drops a
/// dial: a listener of backlog 0 whose accept queue one connection of its own fills, after which
/// Linux drops every SYN it is sent, with no reset.
#[cfg(target_os = "linux")]
struct SilentPort {
    _listener: TcpListener,
    _queued: TcpStream,
    at: SocketAddr,
}

#[cfg(target_os = "linux")]
impl SilentPort {
    fn hold() -> Self {
        use std::os::fd::AsRawFd;
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        // SAFETY: plain system call on this value's own listening socket.
        let rc = unsafe { libc::listen(listener.as_raw_fd(), 0) };
        assert_eq!(rc, 0, "a backlog of none");
        let at = listener.local_addr().expect("its port");
        let queued = TcpStream::connect(at).expect("the connection that fills it");
        // A listening socket's `tcpi_unacked` is how many connections wait to be accepted.
        until("a full accept queue", || {
            tcp_info(listener.as_raw_fd()).is_some_and(|info| info.tcpi_unacked == 1)
        });
        Self {
            _listener: listener,
            _queued: queued,
            at,
        }
    }
}

/// A stream over the loopback is on the host's loopback NIC, as its own end's address says.
/// Turned red by a stream that leaves the question to the provided answer (undetermined).
#[cfg(target_os = "linux")]
#[test]
fn a_loopback_stream_is_on_the_loopback_nic() {
    let (near, _far) = pair();
    let mut named = Vec::new();
    assert!(
        near.interfaces_of(ip_ends(&near).0.ip(), &mut |name: &str| {
            named.push(String::from(name));
        }),
        "the host's list was read"
    );
    assert_eq!(named, ["lo"]);
}

/// A stream reads the MSS of its connection, as upstream's TCP link does on unix, and names its
/// own address's family. Turned red by a stream left at the provided answer, or by one that
/// does not read the option.
#[cfg(unix)]
#[test]
fn a_stream_reads_the_mss_of_its_connection() {
    use wz_session_core::session_init_params::{TcpConnection, TcpMss};
    let (near, _far) = pair();
    let Some(TcpConnection {
        v6,
        mss: TcpMss::Read(mss),
    }) = near.tcp_connection()
    else {
        panic!("a read MSS, got {:?}", near.tcp_connection());
    };
    assert!(!v6, "a connection over the IPv4 loopback");
    assert!(mss > 0, "the stack's MSS, got {mss}");
}

/// A stream names its connection with no MSS read, as upstream's TCP link reads none off a
/// Windows socket, and its own address's family. Turned red by a stream left at the provided
/// answer.
#[cfg(windows)]
#[test]
fn a_stream_names_its_connection_with_no_mss_read() {
    use wz_session_core::session_init_params::{TcpConnection, TcpMss};
    let (near, _far) = pair();
    assert_eq!(
        near.tcp_connection(),
        Some(TcpConnection {
            v6: false,
            mss: TcpMss::Unread,
        })
    );
}

/// The parts of a gathered write reach the peer as one run of bytes, in order, and the write
/// answers every byte of them taken; no part answers none. Turned red by a write that sends
/// the first part alone, or the parts out of order.
#[cfg(unix)]
#[test]
fn a_gathered_write_sends_its_parts_in_order() {
    let (near, mut far) = pair();
    let parts: [&[u8]; 3] = [b"one", b"", b"three"];
    assert_eq!(near.write_gather(&parts), Ok(8));
    let mut got = [0u8; 8];
    far.read_exact(&mut got).expect("the peer reads both parts");
    assert_eq!(&got, b"onethree");
    assert_eq!(near.write_gather(&[]), Ok(0), "no part, no byte");
}

/// A receive buffer held small is what the kernel then reports for the stream, at most twice
/// what was asked (Linux keeps double the value for its own bookkeeping); CONTROL: the buffer
/// the kernel gave the stream before is larger than that.
#[test]
fn a_held_receive_buffer_is_the_one_the_kernel_reports() {
    const ASKED: c_int = 4096;
    let (near, _far) = pair();
    let reported = |stream: &host::TcpSocket| buffer(raw(stream.input_wait()), sys::SO_RCVBUF);
    assert!(
        reported(&near) > 2 * ASKED,
        "CONTROL: the stream began with a larger buffer"
    );
    assert_eq!(near.hold_receive_buffer(ASKED), Ok(()));
    let held = reported(&near);
    assert!(
        (1..=2 * ASKED).contains(&held),
        "the kernel holds {held} bytes for a buffer of {ASKED}"
    );
}

/// A write to a stream this end has shut is the system's refusal, reported as the stream's
/// failure and not read as a full stream that took nothing; the write that waits for room
/// reports it too, where it would wait for room that never comes. CONTROL: the same writes on
/// an open stream deliver their bytes in order.
#[cfg(unix)]
#[test]
fn a_write_to_a_shut_stream_is_refused_and_not_read_as_no_room() {
    let (near, mut far) = pair();
    assert_eq!(near.write(b"ab"), Ok(2), "CONTROL: an open stream takes it");
    near.write_all(b"cd")
        .expect("CONTROL: and every byte of a write that waits");
    let mut got = [0u8; 4];
    far.read_exact(&mut got).expect("the bytes");
    assert_eq!(&got, b"abcd");
    near.shutdown();
    assert_eq!(near.write(b"late"), Err(host::NetError::Write(libc::EPIPE)));
    assert_eq!(
        near.write_all(b"late"),
        Err(host::NetError::Write(libc::EPIPE))
    );
}

/// A connection to an IPv6 address is a socket of its family, both of whose ends the kernel
/// names in it; a listener on one takes connections from it. Needs the host's IPv6 loopback.
#[test]
fn an_ipv6_connection_and_listener_name_their_ends_in_their_family() {
    let far = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).expect("an IPv6 listener");
    let near = host::TcpSocket::connect(far.local_addr().unwrap()).expect("a connection");
    let (taken, from) = far.accept().expect("the far end");
    assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
    assert_eq!(ip_ends(&near).0, from);
    assert_eq!(taken.local_addr().unwrap(), ip_ends(&near).1);

    let listener =
        host::TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).expect("a listener");
    assert!(listener.local().is_ipv6());
    assert_ne!(listener.local().port(), 0);
    let dialler = TcpStream::connect(listener.local()).expect("a connection");
    let accepted = accepted(&listener);
    assert_eq!(ip_ends(&accepted).1, dialler.local_addr().unwrap());
    assert_eq!(ip_ends(&accepted).0, listener.local());
}

/// A stream whose peer does not read stops being writable once the stacks hold all they
/// will, and is writable again once the peer reads: the room a sender of the cooperative
/// engine waits for. Each read of the peer's finds bytes, since a stream with no room holds some.
#[cfg(unix)]
#[test]
fn a_stream_the_peer_does_not_read_stops_being_writable_until_it_reads() {
    let (near, mut far) = pair();
    assert!(near.wait_writable(LONG_US).0, "an empty stream takes bytes");
    let written = filled(&near, || true);
    let mut buf = [0u8; 64 * 1024];
    let mut read = 0usize;
    while !near.wait_writable(0).0 {
        let n = far.read(&mut buf).expect("the far end reads");
        assert_ne!(n, 0, "the stream ended");
        read += n;
        assert!(read <= written, "read more than was written");
    }
    assert!(read > 0, "the room came of the peer's reads");
    assert!(
        near.wait_writable(LONG_US).0,
        "read down, the stream takes bytes again"
    );
}

/// A write that does not wait takes what the stream has room for and says how much: all of a
/// write to a stream with room, in order, and nothing once the peer has stopped reading and
/// the stacks hold all they will, which it answers at once where a write that waits would wait
/// for the peer.
#[test]
fn a_write_that_does_not_wait_takes_what_the_stream_has_room_for() {
    let (near, mut far) = pair();
    assert_eq!(
        near.write(b"hello"),
        Ok(5),
        "a stream with room takes it all"
    );
    let mut got = [0u8; 5];
    far.read_exact(&mut got).expect("the far end reads");
    assert_eq!(&got, b"hello");
    assert!(
        filled(&near, || true) > 0,
        "the stream took bytes before it filled"
    );
}

/// A stream is non-blocking once it carries bytes, dialled, made from a connect begun without
/// waiting, or accepted: a send to a stream the peer does not read then answers nothing taken
/// at once on every host, where macOS's send waits for room on a blocking descriptor whatever
/// flag it passes. Turned red by a connect, a made connect or an accept that leaves the
/// descriptor blocking.
#[cfg(unix)]
#[test]
fn a_dialled_a_made_and_an_accepted_stream_never_block() {
    let (near, _far) = pair();
    assert!(non_blocking(raw(near.input_wait())), "a dialled stream");

    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let mut made = host::TcpSocket::connect_started(listener.local_addr().expect("its port"))
        .expect("a connect begun");
    until("a made connect", || {
        made.connected().expect("the connect is not refused")
    });
    assert!(
        non_blocking(raw(made.input_wait())),
        "a stream made from a connect begun"
    );

    let (listening, port) = listening();
    let _dialler = std_connect(port);
    assert!(
        non_blocking(raw(accepted(&listening).input_wait())),
        "an accepted stream"
    );
}

/// A timed wait for room says whether it found some and how long it waited: room on an empty
/// stream is found, and a stream the peer does not read is waited on for the time asked.
/// Turned red by a wait that ends before its time with no room, or reports no time of it.
#[cfg(unix)]
#[test]
fn a_timed_wait_for_room_reports_the_time_it_took() {
    use std::os::fd::AsRawFd;

    let (near, far) = pair();
    // Small buffers at both ends, so the stacks are full after a few writes: a loopback
    // connection grows them to megabytes otherwise.
    set_buffer(raw(near.input_wait()), sys::SO_SNDBUF, 4096);
    set_buffer(far.as_raw_fd(), sys::SO_RCVBUF, 4096);
    assert!(near.wait_writable(LONG_US).0, "an empty stream takes bytes");
    let mut took_us = 0;
    filled(&near, || {
        let (room, took) = near.wait_writable(20_000);
        took_us = took;
        !room
    });
    assert!(took_us >= 10_000, "the time it waited: {took_us} us");
}

/// A wait to write on a stream whose peer reads nothing ends as the peer sends, where input is
/// asked for, and as the peer ends its half of the stream, and is told which of them it was.
/// CONTROL: the stream has no room, and none of either came. Turned red by a wait for room alone.
#[test]
fn a_wait_to_write_tells_the_peers_input_and_its_end() {
    let (near, mut far) = pair();
    // The stacks may move bytes on after a refused write, and make the room they make first.
    let wakes = |timeout_us, input, woke| {
        until("a wait to write that ends so", || {
            filled(&near, || true);
            near.wait_to_write(timeout_us, input).0 == woke
        });
    };
    wakes(0, true, WriteWake::Spent);
    far.write_all(b"word").expect("the peer sends");
    wakes(LONG_US, true, WriteWake::Input);
    wakes(0, false, WriteWake::Spent);
    far.shutdown(Shutdown::Write).expect("the peer ends");
    wakes(LONG_US, false, WriteWake::PeerLeft);
}

/// A link its stack set to be waited on by its owner, over a TCP stream, names that
/// stream's descriptor to its owner. Turned red by a stream of this type whose
/// `input_wait` names nothing, whose link then stays waited for in its own loop.
#[cfg(unix)]
#[test]
fn a_stream_link_its_owner_waits_for_names_the_streams_wait() {
    let (near, _far) = pair();
    let named = near.input_wait();
    assert!(
        named.is_some(),
        "CONTROL: an opened stream names its descriptor"
    );
    let tx: TxRegion = TxRegion::heap(2, 2048);
    let link: LinkBody<OneStream<host::TcpSocket>> = wz_runtime_coop::stream_link::link_over(
        near,
        wz_runtime_coop::link_storage::RxRegion::own(vec![0u8; 4096]),
        tx,
    )
    .expect("the place holds the socket's type")
    .into();
    let link = link.waited_by_owner();
    assert_eq!(link.input_wait(), named);
}

/// A dial and a port size their sockets as the endpoint's `#config` states, the kernel
/// reporting what it reports of a socket set to the same sizes directly, and a connection the
/// port accepts takes the port's; an endpoint that states none leaves the kernel's own, and a
/// value the grammar refuses opens nothing. Turned red by a dial or a listener that drops the
/// endpoint (`StreamDial::dial_for` and `listen_for` left to the provided forms, which refuse).
#[cfg(feature = "stream-socket-buffers")]
#[test]
fn a_dial_and_a_port_size_their_sockets_as_the_endpoint_states() {
    let (send, receive) = (
        reported_of(sys::SO_SNDBUF, 8192),
        reported_of(sys::SO_RCVBUF, 16384),
    );

    let port = host::TcpListener::bind_sized(
        at(0),
        wz_runtime_coop::stream_link::endpoint_buffers(
            "tcp/127.0.0.1:0#so_sndbuf=8192;so_rcvbuf=16384",
        )
        .expect("the endpoint's buffers"),
    )
    .expect("a sized port");
    assert_eq!(buffer(raw(port.input_wait()), sys::SO_RCVBUF), receive);
    let to = port.local();
    let text = format!("tcp/127.0.0.1:{}#so_rcvbuf=16384;so_sndbuf=8192", to.port());
    let near = host::TcpDial::DEFAULT
        .dial_for(to, DialPeer::of(&text))
        .expect("a sized dial");
    assert_eq!(buffer(raw(near.input_wait()), sys::SO_SNDBUF), send);
    assert_eq!(buffer(raw(near.input_wait()), sys::SO_RCVBUF), receive);
    #[cfg(unix)]
    assert_eq!(
        buffer(raw(accepted(&port).input_wait()), sys::SO_RCVBUF),
        receive,
        "an accepted connection takes the port's"
    );

    let plain = host::TcpDial::DEFAULT
        .dial_for(to, DialPeer::of(&format!("tcp/{to}")))
        .expect("CONTROL: a dial of an endpoint that states no buffer");
    assert_ne!(
        buffer(raw(plain.input_wait()), sys::SO_RCVBUF),
        receive,
        "CONTROL: the kernel's own buffer differs"
    );
    assert_eq!(
        host::TcpDial::DEFAULT
            .dial_for(to, DialPeer::of(&format!("tcp/{to}#so_rcvbuf=big")))
            .err(),
        Some(LinkOpenError::Unsupported)
    );
    let listened = host::TcpDial::DEFAULT
        .listen_for(at(0), "tcp/127.0.0.1:0#so_rcvbuf=16384", None)
        .expect("a sized port through the dial");
    assert_ne!(listened.local().port(), 0);
    #[cfg(unix)]
    {
        let _near = std_connect(listened.local().port());
        let far = accepted(&listened);
        assert_eq!(buffer(raw(far.input_wait()), sys::SO_RCVBUF), receive);
    }
    assert!(host::TcpDial::DEFAULT
        .listen_for(at(0), "tcp/127.0.0.1:0#so_sndbuf=-1", None)
        .is_err());
}

/// A `udp/` dial and port size their sockets as the endpoint's `#config` states, the kernel
/// reporting what it reports of a socket set to the same sizes directly; an endpoint that states
/// none (the CONTROL) leaves the system's own, and a value that is no size opens nothing. Turned red
/// by a dial or a port that opens and leaves the buffers it was asked for unset (`size_socket`).
#[cfg(feature = "stream-socket-buffers")]
#[test]
fn a_udp_dial_and_port_size_their_sockets_as_the_endpoint_states() {
    use wz_runtime_coop::udp_link::{dial_socket, listen_socket, DatagramSocket as _};
    use wz_session_core::policy::UdpInterfaceBind;

    let (send, receive) = (
        reported_of(sys::SO_SNDBUF, 8192),
        reported_of(sys::SO_RCVBUF, 16384),
    );
    let by = UdpInterfaceBind::Address;
    let listened = |config: &str| {
        listen_socket::<host::UdpSocket>(&(), at(0), &format!("udp/127.0.0.1:0{config}"), by)
    };
    let port = listened("#so_sndbuf=8192;so_rcvbuf=16384").expect("a sized port");
    assert_eq!(buffer(raw(port.input_wait()), sys::SO_SNDBUF), send);
    assert_eq!(buffer(raw(port.input_wait()), sys::SO_RCVBUF), receive);
    let peer = port.local();
    let dial = |config: &str| {
        dial_socket::<host::UdpSocket>(
            &(),
            LOOPBACK.into(),
            peer,
            &format!("udp/{peer}{config}"),
            by,
        )
    };
    let near = dial("#so_rcvbuf=16384;so_sndbuf=8192").expect("a sized dial");
    assert_eq!(buffer(raw(near.input_wait()), sys::SO_SNDBUF), send);
    assert_eq!(buffer(raw(near.input_wait()), sys::SO_RCVBUF), receive);

    let plain = dial("").expect("CONTROL: a dial of an endpoint that states no buffer");
    assert_ne!(
        buffer(raw(plain.input_wait()), sys::SO_RCVBUF),
        receive,
        "CONTROL: the system's own buffer differs"
    );
    assert_eq!(
        dial("#so_rcvbuf=big").err(),
        Some(LinkOpenError::Unsupported)
    );
    assert!(listened("#so_sndbuf=-1").is_err());
}

/// A dial of a kind's layer gives each socket it opens the layer where the endpoint states no
/// buffer, the endpoint's own laid over it key by key, a dial no endpoint names and a port
/// alike, each read back from the kernel against a socket set directly; the dial of no layer
/// is the CONTROL. Turned red by a dial that drops its layer (`layer()` answering `NONE`) or
/// lays it over the endpoint's own.
#[cfg(feature = "stream-socket-buffers")]
#[test]
fn a_dial_of_a_kinds_layer_sizes_its_sockets_beneath_the_endpoints_own() {
    let (send, receive, endpoints) = (
        reported_of(sys::SO_SNDBUF, 8192),
        reported_of(sys::SO_RCVBUF, 16384),
        reported_of(sys::SO_RCVBUF, 32768),
    );
    let layered = host::TcpDial::of_layer(StreamBuffers {
        send: Some(8192),
        receive: Some(16384),
    });
    assert_ne!(layered, host::TcpDial::DEFAULT);
    let port = host::TcpListener::bind(at(0)).expect("a port");
    let to = port.local();

    let plain = host::TcpDial::DEFAULT.dial(to).expect("CONTROL: a dial");
    assert_ne!(
        buffer(raw(plain.input_wait()), sys::SO_RCVBUF),
        receive,
        "CONTROL: the kernel's own buffer differs"
    );
    let near = layered.dial(to).expect("a dial of the layer");
    assert_eq!(buffer(raw(near.input_wait()), sys::SO_SNDBUF), send);
    assert_eq!(buffer(raw(near.input_wait()), sys::SO_RCVBUF), receive);
    let started = layered.dial_started(to).expect("a dial of the layer begun");
    assert_eq!(buffer(raw(started.input_wait()), sys::SO_RCVBUF), receive);
    let unnamed = layered
        .dial_for(to, DialPeer::NONE)
        .expect("a dial no endpoint names");
    assert_eq!(buffer(raw(unnamed.input_wait()), sys::SO_RCVBUF), receive);
    let text = format!("tcp/127.0.0.1:{}#so_rcvbuf=32768", to.port());
    let over = layered
        .dial_for(to, DialPeer::of(&text))
        .expect("a dial of the endpoint over the layer");
    assert_eq!(
        buffer(raw(over.input_wait()), sys::SO_SNDBUF),
        send,
        "the layer's"
    );
    assert_eq!(
        buffer(raw(over.input_wait()), sys::SO_RCVBUF),
        endpoints,
        "the endpoint's own"
    );
    let listened = layered.listen(at(0)).expect("a port of the layer");
    assert_ne!(listened.local().port(), 0);
    #[cfg(unix)]
    {
        let _near = std_connect(listened.local().port());
        let far = accepted(&listened);
        assert_eq!(buffer(raw(far.input_wait()), sys::SO_RCVBUF), receive);
    }
    let listened = layered
        .listen_for(at(0), "tcp/127.0.0.1:0#so_rcvbuf=32768", None)
        .expect("a port of the endpoint over the layer");
    assert_ne!(listened.local().port(), 0);
    #[cfg(unix)]
    {
        let _near = std_connect(listened.local().port());
        let far = accepted(&listened);
        assert_eq!(buffer(raw(far.input_wait()), sys::SO_RCVBUF), endpoints);
        assert_eq!(buffer(raw(far.input_wait()), sys::SO_SNDBUF), send);
    }
}

/// A dial's socket and a port's are placed as the endpoint states, read back from the kernel: on the
/// device it names, a dial's at the address it binds by, a port's at the address listened on whatever
/// address it binds by, and each with its mark, which a connection the port accepts takes. An
/// endpoint that states none (the CONTROL) is on no device and marked with nothing. What no socket
/// can be placed at opens nothing. Turned red by a dial or a port that drops the endpoint's place
/// (`StreamDial::dial_for` and `listen_for` handed `SocketPlace::NONE`), or by an option left out of
/// `stated_options`.
#[cfg(all(feature = "link-socket-place", target_os = "linux"))]
#[test]
fn a_dial_and_a_port_are_placed_as_the_endpoint_states() {
    use wz_host_test_support::socket_place::{of, Place};

    let port = host::TcpDial::DEFAULT
        .listen_for(
            at(0),
            "tcp/127.0.0.1:0#iface=lo;bind=127.0.0.9:0;dscp=0x28",
            None,
        )
        .expect("a placed port");
    let to = port.local();
    let placed = |device: &str, class, local: SocketAddr| {
        let SocketAddr::V4(local) = local else {
            panic!("an IPv4 address: {local}");
        };
        let device = device.to_owned();
        Place {
            device,
            class,
            local,
        }
    };
    assert_eq!(of(raw(port.input_wait())), placed("lo", 0x28, to));
    let dial = |config: &str| {
        host::TcpDial::DEFAULT.dial_for(to, DialPeer::of(&format!("tcp/{to}{config}")))
    };

    // The ends of a dial begun are the kernel's once it is made.
    let made = |config: &str| {
        let mut near = dial(config).unwrap_or_else(|refused| panic!("{config}: {refused:?}"));
        until("a dial being made", || {
            near.connected().expect("no refusal").then_some(())
        });
        near
    };

    let near = made("#bind=127.0.0.2:0;dscp=0x50");
    let (local, _) = ip_ends(&near);
    assert_eq!(local.ip(), Ipv4Addr::new(127, 0, 0, 2));
    assert_eq!(of(raw(near.input_wait())), placed("", 0x50, local));
    let far = accepted(&port);
    assert_eq!(of(raw(far.input_wait())).class, 0x28, "the port's");

    let near = made("#iface=lo");
    assert_eq!(
        of(raw(near.input_wait())),
        placed("lo", 0, ip_ends(&near).0)
    );
    let near = made("");
    assert_eq!(
        of(raw(near.input_wait())),
        placed("", 0, ip_ends(&near).0),
        "CONTROL"
    );

    for refused in [
        "#iface=lo;bind=127.0.0.2:0",
        "#bind=[::1]:0",
        "#bind=nowhere",
    ] {
        assert_eq!(
            dial(refused).err(),
            Some(LinkOpenError::Unsupported),
            "{refused}"
        );
    }
    for refused in ["#iface=wz-no-such-if0", "#bind=192.0.2.1:0"] {
        assert_eq!(
            dial(refused).err(),
            Some(LinkOpenError::Refused),
            "{refused}"
        );
    }
}

/// A link that took only part of a frame is woken by its stream's room alone: its owner's
/// wait, made for room as well while the link owes the stream (`LinkWait::input_or_room`),
/// ends once the far end reads, with no input and no send, and the one step it wakes writes the
/// rest, every frame arriving whole and in order. CONTROL: the owner's wait for input alone, while
/// nothing is owed and the stream has room, finds nothing. A link of a build without `ws`
/// writes each frame whole in its call and owes nothing (`wz-runtime-coop/keeps-rest`, which
/// `ws` names).
#[cfg(all(unix, feature = "ws"))]
#[test]
fn a_link_that_owes_the_stream_is_woken_by_room_and_writes_the_rest() {
    let (near, mut far) = pair();
    let link: LinkBody<OneStream<host::TcpSocket>> =
        StreamFlow::with_buffers(near, 4096, TxRegion::heap(2, 2048))
            .expect("the place holds the socket's type")
            .into();
    let link = link.waited_by_owner();
    let on = link.input_wait().expect("the owner's wait");

    assert!(!link.owes_write(), "CONTROL: nothing is owed");
    assert_eq!(
        waits(1).wait_ready(&mut [LinkWait::input(on)], 0),
        0,
        "CONTROL: a wait for input alone is not woken by room"
    );

    let frame = [0x5au8; 1000];
    let mut frames = 0usize;
    while !link.owes_write() {
        assert_eq!(
            link.send_blocking(&frame, Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        frames += 1;
        assert!(frames < 1 << 16, "the stream never filled");
    }
    let total = frames * (2 + frame.len());
    let reader = std::thread::spawn(move || {
        let mut got = vec![0u8; total];
        far.read_exact(&mut got).expect("every frame arrives");
        got
    });
    let mut wakes = 0;
    while link.owes_write() {
        // It ends: the reader reads until every byte came, which leaves the stream room.
        waits(1).wait(&[LinkWait::input_or_room(on)], LONG_US);
        wakes += 1;
        link.service();
        assert!(wakes < 100, "the rest was never written");
    }
    assert_eq!(wakes, 1, "one wake, and its step wrote the rest");
    let got = reader.join().expect("the reader");
    for (i, written) in got.chunks(2 + frame.len()).enumerate() {
        assert_eq!(&written[..2], &1000u16.to_le_bytes(), "frame {i}'s length");
        assert!(written[2..].iter().all(|&b| b == 0x5a), "frame {i}'s bytes");
    }
}

/// The link of a session over `near`, whose close waits as a session's does.
#[cfg(target_os = "linux")]
fn session_link(near: host::TcpSocket) -> LinkBody<OneStream<host::TcpSocket>> {
    use wz_session_core::link::{TxPipeline, TxQueueShape};
    let link: LinkBody<OneStream<host::TcpSocket>> =
        StreamFlow::with_buffers(near, 4096, TxRegion::heap(2, 2048))
            .expect("the place holds the socket's type")
            .into();
    link.shape_tx_queue(TxQueueShape {
        sizes: [TxQueueShape::DEFAULT_SIZE; wz_session_core::qos::Priority::NUM],
        qos: false,
        batch_bytes: 1024,
        queue_unit_bytes: 1024,
        pipeline: TxPipeline {
            close_wait_us: 50_000,
            ..TxPipeline::DEFAULT
        },
    });
    link
}

/// A peer that never ends its stream holds a close, once its stack has the link's bytes, for the
/// lease it said and no longer, and what it had sent, unread at the close, resets nothing: it reads
/// every byte and then the end of the stream. The peer stands to the test's end, and the clock the
/// link's reader reads stands at the lease's end, short of the linger. The CONTROL is the clock a
/// microsecond short of it. Turned red, as a run that says it waits and never ends, by a close that
/// waits for its peer's end past its silence
/// (`wz_runtime_coop::stream_link::StreamFlow::read_out_turn`) or a stack read as holding some while
/// it holds none (`PosixTcpSocket::holds_sent`), and as a reset by one that lets go of the socket
/// with the peer's bytes unread.
#[cfg(target_os = "linux")]
#[test]
fn a_close_lets_go_of_a_peer_that_has_every_byte_and_was_silent_for_its_lease() {
    use wz_runtime_coop::session_drive::CloseTurn;
    use wz_session_core::link::{CloseWait, LostCause};

    let (near, mut far) = pair();
    let link = session_link(near);
    let frame = [0x5au8; 1000];
    assert_eq!(
        link.send_blocking(&frame, Reliability::Reliable),
        LinkSendOutcome::Sent
    );
    const LEASE_MS: u64 = 5_000;
    const QUIET_US: u64 = LEASE_MS * 1_000;
    link.set_lease(LEASE_MS);
    far.write_all(b"unread").expect("the peer's send");
    link.close(CloseWait::PeerEnd);
    assert_eq!(link.lost(), None, "CONTROL: the peer is left to the reader");
    // It comes: the peer's stack has room for the frame. The due is the silence's from then on.
    until("the peer's stack to have every byte", || {
        link.read_out_turn(0) == CloseTurn::Reads { due_us: QUIET_US }
    });
    assert_eq!(
        link.read_out_turn(QUIET_US - 1),
        CloseTurn::Reads { due_us: QUIET_US },
        "CONTROL: a live peer may speak still"
    );
    assert_eq!(link.read_out_turn(QUIET_US), CloseTurn::Ended);
    assert_eq!(link.lost(), Some(LostCause::ClosedHere));
    drop(link);
    let mut got = Vec::new();
    far.read_to_end(&mut got)
        .expect("the end of the stream, nothing reset");
    assert_eq!(got.len(), 2 + frame.len(), "every byte reached the peer");
}

/// What a stack does with what it holds for its program once the connection is reset, the peer's send
/// to an end let go of answered so: Linux's gives it, Windows's throws it away. A link's close
/// listens to its peer past the last acknowledgement for the second
/// (`StreamSocket::holds_sent`). The peer reads only once a send of its own failed, which the reset
/// made of it. Turned red by a host whose stack does otherwise, where the close may wait for less.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_reset_takes_what_a_program_had_not_read_on_windows_alone() {
    let (near, mut far) = pair();
    let sent = [0x5au8; 1000];
    assert_eq!(near.write(&sent), Ok(sent.len()));
    near.shutdown();
    // It comes: the peer's stack has room for the bytes.
    until("the peer's stack to have every byte", || !near.holds_sent());
    drop(near);
    // It comes: the stack answers a send on a connection let go of with a reset.
    until("the reset of the peer's connection", || {
        far.write(b"k").is_err()
    });
    let mut got = [0u8; 1000];
    let read = far.read_exact(&mut got);
    if cfg!(windows) {
        // Windows names a reset by the send it answered or by the peer.
        let refused = read.expect_err("the reset took what the stack had").kind();
        assert!(
            matches!(
                refused,
                std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::ConnectionReset
            ),
            "{refused:?}"
        );
    } else {
        read.expect("what the peer's stack had before the reset");
        assert_eq!(got, sent);
    }
}

/// What a stream says its peer acknowledged is what reached the peer's stack, not what this end's
/// took: it falls short of the bytes written while the peer reads none and both stacks are full, and
/// comes to every one of them once the peer read them. Turned red by a count of what was written or
/// is held (`StreamSocket::peer_counts`), or by a place of the kernel's structure read wrong.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn what_a_peer_acknowledged_is_what_its_stack_took() {
    let (near, mut far) = pair();
    let start = near.peer_counts().expect("the system counts it").acked;
    let acked = || {
        let now = near.peer_counts().expect("the system counts it").acked;
        now.wrapping_sub(start) as usize
    };
    let written = filled(&near, || true);
    let read_none = acked();
    assert!(
        read_none < written,
        "{read_none} of {written} bytes acknowledged, and this end's stack is full"
    );
    // It ends: every byte was written.
    far.read_exact(&mut vec![0u8; written])
        .expect("what was written");
    // It comes: the peer's stack has room for the rest.
    until("every byte acknowledged", || acked() == written);
}

/// What a stream says its peer has still to acknowledge is what this end's stack was handed and the
/// peer's did not take: with what was acknowledged it is every byte written, while the peer reads
/// none and once it read them, and none of them then. Turned red by a count of the bytes on their
/// way alone, or by one that leaves out what a full stack holds (`StreamSocket::peer_counts`).
#[cfg(any(target_os = "linux", windows))]
#[test]
fn what_a_peer_has_still_to_take_is_what_was_written_and_not_acknowledged() {
    let (near, mut far) = pair();
    let start = near.peer_counts().expect("the system counts it").acked;
    let written = filled(&near, || true);
    let sums = || {
        let counts = near.peer_counts().expect("the system counts it");
        (counts.acked.wrapping_sub(start) as usize) + counts.held as usize == written
    };
    // It comes: what is on its way is acknowledged, and nothing more is sent to a full peer.
    until("the two to be what was written", sums);
    let held = near.peer_counts().expect("the system counts it").held;
    assert_ne!(held, 0, "CONTROL: the peer reads none");
    // It ends: every byte was written.
    far.read_exact(&mut vec![0u8; written])
        .expect("what was written");
    // It comes: the peer's stack has room for the rest.
    until("nothing held for the peer", || {
        near.peer_counts().expect("the system counts it").held == 0
    });
}

/// What a stream took behind the end of its peer, whose host answers it with a reset, stays counted as what
/// that peer has still to acknowledge, and the end alone of a stream reset since is none. CONTROL: the
/// stream took the bytes, and takes none once the reset came. Turned red by a count that a reset clears, or
/// that takes the end of the stream for a byte (`StreamSocket::peer_counts`).
#[cfg(target_os = "linux")]
#[test]
fn what_a_stream_took_past_its_peers_end_stays_unacknowledged() {
    for shuts in [false, true] {
        let (near, far) = pair();
        let held = || near.peer_counts().expect("the system counts it").held;
        if shuts {
            // Its peer lets go of what it did not read, which resets the stream behind its end.
            near.write_all(b"unread").expect("CONTROL: it stands");
            until("every byte in the peer's stack", || held() == 0);
            near.shutdown();
        }
        drop(far);
        if !shuts {
            near.wait_readable(-1);
            near.write_all(b"behind")
                .expect("CONTROL: the stack takes it");
        }
        let reset = || {
            let state = tcp_info(raw(near.input_wait()))
                .expect("a stream")
                .tcpi_state;
            state == 7
        };
        until("the reset", reset);
        assert_eq!(held(), if shuts { 0 } else { 6 }, "shuts {shuts}");
    }
}

/// The end of a stream is no byte its peer has still to take: a stream shut while the peer reads none
/// and both stacks are full says as many as before, and one whose peer reads on comes to none. The
/// CONTROL is that it holds some as it is shut. Turned red by a count that takes the end for one
/// (`StreamSocket::peer_counts`).
#[cfg(any(target_os = "linux", windows))]
#[test]
fn the_end_of_a_stream_is_no_byte_its_peer_has_still_to_take() {
    let (near, mut far) = pair();
    let start = near.peer_counts().expect("the system counts it").acked;
    let written = filled(&near, || true);
    let counts = || near.peer_counts().expect("the system counts it");
    let sums = |counts: &wz_runtime_coop::session_drive::PeerCounts| {
        counts.acked.wrapping_sub(start) as usize + counts.held as usize
    };
    // It comes: what is on its way is acknowledged, and nothing more is sent to a full peer.
    until("the two to be what was written", || {
        sums(&counts()) == written
    });
    near.shutdown();
    let shut = counts();
    assert_ne!(shut.held, 0, "CONTROL: the peer reads none");
    assert_eq!(sums(&shut), written, "{shut:?}");
    // It ends: every byte was written, and the stream's end behind them.
    let mut read = Vec::new();
    far.read_to_end(&mut read).expect("what was written");
    assert_eq!(read.len(), written, "CONTROL: the peer read all");
    until("nothing held for the peer", || counts().held == 0);
}

/// What a stream says came from its peer is what its stack took of it, though no one reads it here,
/// and stays as it is while the peer sends nothing. Turned red by a count of what was read or of what
/// was sent (`StreamSocket::peer_counts`), or by a place of the kernel's structure read wrong.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn what_came_from_a_peer_is_counted_with_none_of_it_read() {
    let (mut near, mut far) = pair();
    let came = |near: &host::TcpSocket| near.peer_counts().expect("the system counts it").came;
    let start = came(&near);
    assert_eq!(near.write(&[0x5a; 700]), Ok(700));
    assert_eq!(came(&near), start, "what was sent is not counted");
    for (at, sent) in [(1, 1_000), (2, 24)] {
        let before = came(&near);
        far.write_all(&vec![at; sent]).expect("the peer's send");
        // It comes: this end's stack has room.
        until("the bytes to come", || {
            came(&near).wrapping_sub(before) as usize == sent
        });
    }
    let mut got = [0u8; 2_000];
    let read = near.try_read(&mut got).expect("a read of a sound stream");
    assert_eq!(read, Some(1_024));
    assert_eq!(
        came(&near).wrapping_sub(start),
        1_024,
        "a read takes none off"
    );
}

/// A link closed while its stack still holds bytes its peer has not read, the peer sending
/// once more before it reads them (a keep-alive, which a subscriber that has fallen behind
/// still sends), loses none of them: the close ends the sending half behind the last byte
/// and holds the socket until the stack holds nothing more for the peer, so the peer reads every
/// frame and then the end of the stream. The peer sends once the kernel says this end's sending
/// half is ended, where a close that let go of the socket then left the stack's bytes to a
/// connection the peer's send resets; how long the close may wait is the link's own clock's, and
/// is told over a stream in memory (`wz_runtime_coop::stream_link`). Its PRECONDITION fails it as a
/// premise that does not hold: the stack held bytes for the peer when the close began. The link
/// is lost as this side's close ended in order (`LostCause::ClosedHere`): its peer had it all, and a
/// link that ends on both sides names the end whose close began it.
/// The close leaves the peer to the link's reader, which reads it out. Turned red by a
/// close that lets go of its peer once all is written, a stack read as holding nothing while it
/// holds some (`PosixTcpSocket::holds_sent`), or a loss told as anything but its own close's end
/// (`wz_runtime_coop::stream_link::StreamFlow::close_turn`).
#[cfg(target_os = "linux")]
#[test]
fn a_close_leaves_its_peer_every_byte_the_stack_held_for_it() {
    use std::os::fd::AsRawFd;
    use wz_runtime_coop::session_drive::CloseTurn;
    use wz_session_core::link::{CloseWait, LostCause};

    /// The state (`tcpi_state`) of an end neither side has ended.
    const ESTABLISHED: u8 = 1;
    /// More than the peer's stack holds, and few enough that it reads them in a part of the linger
    /// (`LINK_CLOSE_LINGER_US`): a window this small moves a few of them at a time.
    const FRAMES: usize = 20;
    let (near, mut far) = pair();
    // A peer whose stack holds little, so most of what is sent waits in this end's.
    set_buffer(far.as_raw_fd(), sys::SO_RCVBUF, 4096);
    let own = raw(near.input_wait());
    set_buffer(own, sys::SO_SNDBUF, 1 << 20);
    let link = session_link(near);
    // As a session's link is told: one told none hears a peer's silence as over at once.
    link.set_lease(10_000);
    let frame = [0x5au8; 1000];
    for _ in 0..FRAMES {
        assert_eq!(
            link.send_blocking(&frame, Reliability::Reliable),
            LinkSendOutcome::Sent
        );
    }
    let mut queued: c_int = 0;
    // SAFETY: `queued` is a live, writable `c_int`, which the request writes.
    let rc = unsafe { libc::ioctl(own, libc::TIOCOUTQ, &mut queued as *mut c_int) };
    assert_eq!(rc, 0, "the stack reports what it holds");
    assert!(
        queued > 0,
        "PRECONDITION: the stack holds bytes the peer has not read ({queued})"
    );

    let total = FRAMES * (2 + frame.len());
    let peer = std::thread::spawn(move || {
        // It comes: the close below ends the sending half, and holds the socket until this peer
        // ended its own; a close that lets go of the socket leaves no such stream to look at.
        until("the close's end of its sending half", || {
            tcp_info(own).is_none_or(|info| info.tcpi_state != ESTABLISHED)
        });
        far.write_all(b"k").expect("the peer's send");
        let mut got = Vec::with_capacity(total);
        // It ends: the close ended the stream, or a reset does.
        far.read_to_end(&mut got).map(|_| got)
    });
    link.close(CloseWait::PeerEnd);
    assert_eq!(link.lost(), None, "CONTROL: the peer is left to the reader");
    // It comes: the peer reads to this stream's end. Read at one reading of the clock, so the linger
    // is not what ends it.
    until("the peer read out by the link's reader", || {
        !matches!(link.read_out_turn(0), CloseTurn::Reads { .. })
    });
    assert_eq!(
        link.lost(),
        Some(LostCause::ClosedHere),
        "the close ended in order, its peer having it all"
    );
    drop(link);
    let got = peer
        .join()
        .expect("the peer")
        .expect("the peer read to the end of the stream, nothing reset");
    assert_eq!(got.len(), total, "every byte reached the peer");
    for (i, written) in got.chunks(2 + frame.len()).enumerate() {
        assert_eq!(&written[..2], &1000u16.to_le_bytes(), "frame {i}'s length");
        assert!(written[2..].iter().all(|&b| b == 0x5a), "frame {i}'s bytes");
    }
}

/// A wait for room on the handle the stream names answers as the socket's own wait does:
/// it has room while the stream takes bytes, and none once the peer has stopped reading.
#[test]
fn a_wait_for_room_on_the_streams_handle_answers_as_the_socket_does() {
    let (near, _far) = pair();
    let on = near.room_wait().expect("the stream's handle");
    let waits = waits(8);
    assert!(waits.wait_room(on, LONG_US), "an empty stream takes bytes");
    // The handle's answer is part of the event: no room by the socket alone waits on.
    filled(&near, || !waits.wait_room(on, 0));
}

#[test]
fn a_connection_names_both_its_ends() {
    let (near, far) = pair();
    assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
    assert_eq!(ip_ends(&near).0, far.peer_addr().unwrap());
    assert_ne!(ip_ends(&near).0.port(), 0);
}

/// A connect begun without waiting is made once the listener has it, names both its ends from
/// then on and carries bytes; one to a port nobody listens on is refused, at once or when it is
/// asked.
#[test]
fn a_connect_begun_without_waiting_is_made_or_refused_when_asked() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let port = listener.local_addr().expect("its port").port();
    let mut near = host::TcpSocket::connect_started(at(port)).expect("a connect begun");
    until("a made connect", || {
        near.connected().expect("the connect is not refused")
    });
    let (mut far, _) = listener.accept().expect("the far end");
    assert_eq!(ip_ends(&near).1, listener.local_addr().unwrap());
    assert_eq!(ip_ends(&near).0, far.peer_addr().unwrap());
    near.write_all(b"made")
        .expect("a made connection carries bytes");
    let mut got = [0u8; 4];
    far.read_exact(&mut got).expect("the bytes");
    assert_eq!(&got, b"made");

    let held = RefusingPort::hold();
    let refused = match host::TcpSocket::connect_started(at(held.port)) {
        Err(at_once) => at_once,
        Ok(mut begun) => until("the port's refusal", || match begun.connected() {
            Ok(false) => None,
            Ok(true) => panic!("nothing listens there"),
            Err(refused) => Some(refused),
        }),
    };
    assert_eq!(refused, host::NetError::Connect(codes::REFUSED));
}

/// A connect to a port nobody listens on is refused. CONTROL: the port is held, so the
/// refusal is the port's answer and not that of a number another test was handed. Turned red
/// on macOS by a port held by a socket bound and never listening, whose connect times out.
#[test]
fn a_connection_to_a_closed_port_is_refused() {
    let held = RefusingPort::hold();
    #[cfg(unix)]
    assert_eq!(
        host::TcpListener::bind(at(held.port)).err(),
        Some(host::NetError::Bind(codes::IN_USE)),
        "CONTROL: the port is held"
    );
    match host::TcpSocket::connect(at(held.port)) {
        Err(host::NetError::Connect(e)) => assert_eq!(e, codes::REFUSED),
        Err(other) => panic!("a different error: {other:?}"),
        Ok(_) => panic!("nothing listens there"),
    }
}

/// A dial waited for within a bound gives up on a port that answers no SYN once the bound is
/// spent, refused as a port that did not take it is, and a dial to a port that answers is made
/// with no bound at all. Turned red by `host::TcpDial::dial_for` left at the provided form, a
/// blocking connect that waits out the kernel's SYN retries, minutes, and names their end.
#[cfg(target_os = "linux")]
#[test]
fn a_dial_held_to_a_bound_gives_up_on_a_port_that_answers_no_syn() {
    use wz_runtime_coop::stream_link::made_within;
    let silent = SilentPort::hold();
    let mut begun = host::TcpDial::DEFAULT
        .dial_for(silent.at, DialPeer::NONE)
        .expect("a dial begun");
    assert_eq!(
        begun.connected(),
        Ok(false),
        "the dial came back with its connect unanswered"
    );
    assert_eq!(made_within(begun, 20).err(), Some(LinkOpenError::Refused));
    let live = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let made = host::TcpDial::DEFAULT
        .dial_for(live.local_addr().expect("its port"), DialPeer::NONE)
        .and_then(|begun| made_within(begun, u64::MAX))
        .expect("a port that answers is dialled");
    let (far, _) = live.accept().expect("the far end");
    assert_eq!(ip_ends(&made).0, far.peer_addr().expect("its peer"));
}

#[test]
fn writes_arrive_in_order_as_one_stream() {
    let (near, mut far) = pair();
    let parts: [&[u8]; 4] = [b"\x03\x00", b"abc", b"", b"de"];
    for part in parts {
        near.write_all(part).expect("a send");
    }
    let mut got = [0u8; 7];
    far.read_exact(&mut got).expect("the bytes");
    assert_eq!(&got, b"\x03\x00abcde");
}

#[test]
fn a_large_send_is_written_whole() {
    let (near, mut far) = pair();
    let big = vec![0x5au8; 4 << 20];
    let reader = std::thread::spawn(move || {
        let mut got = Vec::new();
        far.read_to_end(&mut got).expect("the bytes");
        got.len()
    });
    near.write_all(&big[..1]).expect("a send of one byte");
    near.write_all(&big[1..])
        .expect("a send of the rest of four MiB, waiting for room");
    near.shutdown();
    assert_eq!(reader.join().expect("the reader"), big.len());
}

#[test]
fn a_read_takes_what_is_queued_and_says_nothing_yet_without_blocking() {
    let (mut near, mut far) = pair();
    let mut buf = [0u8; 16];
    assert_eq!(near.try_read(&mut buf), Ok(None));
    far.write_all(b"hello").expect("a write");
    assert_eq!(read_exactly(&mut near, 5), b"hello");
    assert_eq!(near.try_read(&mut buf), Ok(None), "and then nothing");
}

#[test]
fn the_peer_closing_the_stream_is_a_read_of_nothing() {
    let (mut near, far) = pair();
    drop(far);
    near.wait_readable(-1);
    let mut buf = [0u8; 16];
    assert_eq!(near.try_read(&mut buf), Ok(Some(0)));
}

#[test]
fn a_shutdown_is_the_end_of_the_stream_at_the_peer() {
    let (near, mut far) = pair();
    near.shutdown();
    let mut buf = [0u8; 16];
    assert_eq!(far.read(&mut buf).expect("a read"), 0);
}

/// On macOS a stream this crate holds, dialled or accepted, is kept from SIGPIPE
/// (`SO_NOSIGPIPE`), Darwin's form of the `MSG_NOSIGNAL` a send passes elsewhere: a C program
/// that loads the library and writes to a peer that left is told `EPIPE`, not ended. A test
/// binary ignores SIGPIPE, so the option is read back rather than the signal awaited. Turned
/// red by a dial that leaves the option off; the accepted half also by an accept that does,
/// where the listener's own setting is not passed on.
#[cfg(target_os = "macos")]
#[test]
fn a_dialled_and_an_accepted_stream_raise_no_sigpipe_on_macos() {
    let no_sigpipe = |on: c_int| option(on, libc::SOL_SOCKET, libc::SO_NOSIGPIPE) != 0;
    let (near, _far) = pair();
    assert!(no_sigpipe(raw(near.input_wait())), "a dialled stream");
    let (listener, port) = listening();
    let _dialler = std_connect(port);
    assert!(
        no_sigpipe(raw(accepted(&listener).input_wait())),
        "an accepted stream"
    );
}

/// The socket a dial opens, the port a node listens on and each connection it accepts ask the
/// kernel to probe an idle connection where the build's `tcp-keepalive` is `on`, as
/// zenoh-pico's are, so a peer that vanished without closing is found below the lease too.
/// Turned red by a dial, a listener or an accept that leaves `SO_KEEPALIVE` as the kernel had
/// it.
#[cfg(unix)]
#[test]
fn a_dialled_and_an_accepted_stream_keep_alive_as_the_build_states() {
    let on = TcpKeepalive::DEFAULT == TcpKeepalive::On;
    let listener = host::TcpListener::bind(at(0)).expect("a listener");
    let near = host::TcpDial::DEFAULT
        .dial(at(listener.local().port()))
        .expect("a connection");
    let far = accepted(&listener);
    assert_eq!(
        kept_alive(raw(listener.input_wait())),
        on,
        "the listening socket"
    );
    assert_eq!(kept_alive(raw(near.input_wait())), on, "a dialled stream");
    assert_eq!(kept_alive(raw(far.input_wait())), on, "an accepted stream");
}

/// `tcp-keepalive` at each of its values, as the session that opens the sockets selects it:
/// `on` keeps a dialled stream, one dialled without waiting, the port and the connection it
/// accepts alive, and `os-default` leaves the four as the kernel opens a socket, which on
/// Linux, Darwin and the BSDs keeps no connection alive. Turned red by a dial or a listener
/// that applies the build's value in place of the one it was given, or by an accept that does
/// not apply its listener's.
#[test]
fn a_dial_and_a_listener_keep_alive_as_the_value_they_were_given() {
    for (keepalive, on) in [(TcpKeepalive::On, true), (TcpKeepalive::OsDefault, false)] {
        let dial = host::TcpDial::DEFAULT.keeping_alive(keepalive);
        let listener = host::TcpListener::bind_with(at(0), StreamBuffers::NONE, keepalive)
            .expect("a listener");
        let port = listener.local().port();
        let near = dial.dial(at(port)).expect("a connection");
        let started = dial.dial_started(at(port)).expect("a connection begun");
        let far = accepted(&listener);
        assert_eq!(
            kept_alive(raw(listener.input_wait())),
            on,
            "{keepalive:?}: the port"
        );
        assert_eq!(
            kept_alive(raw(near.input_wait())),
            on,
            "{keepalive:?}: a dialled stream"
        );
        assert_eq!(
            kept_alive(raw(started.input_wait())),
            on,
            "{keepalive:?}: one begun"
        );
        assert_eq!(
            kept_alive(raw(far.input_wait())),
            on,
            "{keepalive:?}: an accepted one"
        );
    }
}

#[test]
fn nagle_is_off() {
    let (near, _far) = pair();
    assert!(nodelay(raw(near.input_wait())));
}

/// An accepted connection is close-on-exec and non-blocking, as a dialled one is, whichever
/// call of the kernel's made it so (Linux's accept itself, the others' `fcntl`). Turned red by
/// an accept that leaves either flag off (the `accept4` flags, or the calls where the accept
/// takes none).
#[cfg(unix)]
#[test]
fn an_accepted_connection_is_close_on_exec_and_non_blocking() {
    let (listener, port) = listening();
    let _far = std_connect(port);
    let near = accepted(&listener);
    // SAFETY: plain system calls on the accepted socket's own descriptor.
    let (fd_flags, status) = unsafe {
        (
            libc::fcntl(raw(near.input_wait()), libc::F_GETFD),
            libc::fcntl(raw(near.input_wait()), libc::F_GETFL),
        )
    };
    assert!(fd_flags & libc::FD_CLOEXEC != 0, "close-on-exec");
    assert!(status & libc::O_NONBLOCK != 0, "non-blocking");
}

#[test]
fn an_accept_with_no_connection_waiting_answers_at_once() {
    let (listener, _) = listening();
    for _ in 0..3 {
        assert!(matches!(listener.accepted(), Ok(None)));
    }
}

#[test]
fn an_accepted_connection_names_both_its_ends_and_has_nagle_off() {
    let (listener, port) = listening();
    let far = std_connect(port);
    let near = accepted(&listener);
    assert_eq!(ip_ends(&near).0, at(port));
    assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
    assert!(nodelay(raw(near.input_wait())));
}

/// The write that waits writes a MiB whole on a socket whose reads do not wait, room coming as the
/// far end reads: Windows hands an accepted socket its listener's non-blocking mode.
#[test]
fn an_accepted_connection_is_a_stream_in_both_directions_and_its_reads_do_not_block() {
    let (listener, port) = listening();
    let mut far = std_connect(port);
    let mut near = accepted(&listener);
    let mut buf = [0u8; 16];
    assert_eq!(
        near.try_read(&mut buf),
        Ok(None),
        "a read with nothing queued answers at once"
    );
    far.write_all(b"hello").expect("a write");
    assert_eq!(read_exactly(&mut near, 5), b"hello");
    near.write_all(b"\x02\x00ok").expect("a send");
    let mut got = [0u8; 4];
    far.read_exact(&mut got).expect("the bytes");
    assert_eq!(&got, b"\x02\x00ok");
    let big = vec![0x17u8; 1 << 20];
    let reader = std::thread::spawn(move || {
        let mut got = vec![0u8; 1 << 20];
        far.read_exact(&mut got).expect("the bytes");
        got
    });
    near.write_all(&big)
        .expect("a send of one MiB that waits for room");
    assert_eq!(reader.join().expect("the reader"), big);
}

#[cfg(unix)]
#[test]
fn connections_arrive_in_the_order_they_were_made() {
    let (listener, port) = listening();
    let first = std_connect(port);
    let second = std_connect(port);
    assert_eq!(ip_ends(&accepted(&listener)).1, first.local_addr().unwrap());
    assert_eq!(
        ip_ends(&accepted(&listener)).1,
        second.local_addr().unwrap()
    );
}

#[test]
fn a_connection_closed_before_it_is_taken_still_comes_and_reads_as_ended() {
    let (listener, port) = listening();
    drop(std_connect(port));
    let mut near = accepted(&listener);
    near.wait_readable(-1);
    let mut buf = [0u8; 16];
    assert_eq!(near.try_read(&mut buf), Ok(Some(0)));
}

#[cfg(unix)]
#[test]
fn a_port_already_listened_on_is_a_bind_error_not_a_second_listener() {
    let (_held, port) = listening();
    match host::TcpListener::bind(at(port)) {
        Err(host::NetError::Bind(e)) => assert_eq!(e, codes::IN_USE),
        Err(other) => panic!("a different error: {other:?}"),
        Ok(_) => panic!("the port is taken"),
    }
}

/// Ten connections begun at once are all made while the node that listens takes none, as many as
/// zenoh-pico's listener queues, and each is then the listener's to take. On Linux the kernel's own
/// count is read first: the connect past a full queue is dropped there, and made only by its
/// retransmission a second later or not at all. Turned red by a shorter queue.
#[test]
fn ten_connections_begun_at_once_are_made_before_any_is_taken() {
    const AT_ONCE: usize = 10;
    let (listener, port) = listening();
    #[cfg(target_os = "linux")]
    {
        // Of a listening socket the kernel answers its queue's length here (tcp_get_info).
        let queue = tcp_info(raw(listener.input_wait())).expect("a TCP socket");
        assert!(queue.tcpi_sacked as usize >= AT_ONCE, "the queue's length");
    }
    let mut dialled: Vec<host::TcpSocket> = (0..AT_ONCE)
        .map(|_| {
            host::TcpDial::DEFAULT
                .dial_started(at(port))
                .expect("a connection begun")
        })
        .collect();
    until("every connection made", || {
        dialled
            .iter_mut()
            .all(|stream| stream.connected().expect("a sound connection"))
    });
    let taken: Vec<host::TcpSocket> = dialled.iter().map(|_| accepted(&listener)).collect();
    assert_eq!(taken.len(), AT_ONCE);
}

/// A port's socket takes its address though connections of a port closed before it still name it
/// (`SO_REUSEADDR`), so a node that ends and starts again listens where it did. Read back from
/// the kernel: a port let go of to be bound again is any other process's in between.
#[cfg(unix)]
#[test]
fn a_listener_may_take_a_port_closed_connections_still_name() {
    let (listener, _) = listening();
    assert_ne!(
        option(
            raw(listener.input_wait()),
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR
        ),
        0
    );
}

#[cfg(windows)]
#[test]
fn a_closed_listener_frees_its_port_for_the_next() {
    let (listener, port) = listening();
    let far = std_connect(port);
    let near = accepted(&listener);
    drop(listener);
    drop(near);
    drop(far);
    host::TcpListener::bind(at(port)).expect("the closed connections do not hold the port");
}
