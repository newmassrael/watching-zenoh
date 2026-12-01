// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links a pumped face's own thread reads ([`BlockingLink`]): a stream (TCP), each unit one
//! batch with its length prefix taken off, and a datagram link (UDP), each unit one datagram; and
//! the waker that ends a wait from another thread ([`LinkWaker`]), which is what the drive loop's
//! `select!` raced against the read: a get's deadline revised, a request from outside the loop.
//!
//! A wait polls the link's socket beside the waker's (`poll`, `WSAPoll` on Windows) for at most
//! the bound the pump gives, and reads the socket only once the poll says it is readable, so the
//! socket stays in blocking mode and a writer on a clone of it keeps its blocking writes.
//!
//! A stream frames with the two-byte prefix of the universal transport: a session that negotiated
//! lowlatency frames with four once established, and is left to the drive loop.

use std::io::{self, Read};
use std::net::{Ipv4Addr, TcpStream, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_session_core::link::{LostCause, RxFrame};

use super::{BlockingLink, Waited};

/// The longest unit a stream's two-byte prefix announces, with its prefix.
const STREAM_UNIT_MAX: usize = 2 + u16::MAX as usize;

/// The largest datagram a UDP link carries.
const DATAGRAM_MAX: usize = u16::MAX as usize;

#[cfg(unix)]
type Handle = std::os::fd::RawFd;
#[cfg(windows)]
type Handle = std::os::windows::io::RawSocket;

#[cfg(unix)]
fn handle_of<S: std::os::fd::AsRawFd>(socket: &S) -> Handle {
    socket.as_raw_fd()
}

#[cfg(windows)]
fn handle_of<S: std::os::windows::io::AsRawSocket>(socket: &S) -> Handle {
    socket.as_raw_socket()
}

/// What one poll of a link and its waker found readable.
struct Ready {
    link: bool,
    woken: bool,
}

/// A poll's bound in milliseconds: none is `-1`, and a bound past the longest the call takes is
/// that longest.
fn poll_timeout(wait_ms: Option<u64>) -> i32 {
    wait_ms.map_or(-1, |ms| i32::try_from(ms).unwrap_or(i32::MAX))
}

#[cfg(unix)]
fn poll_ready(link: Handle, wake: Handle, wait_ms: Option<u64>) -> io::Result<Ready> {
    let mut fds = [
        libc::pollfd {
            fd: link,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: wake,
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    // SAFETY: `fds` holds two initialised entries and outlives the call, which writes only their
    // `revents`.
    let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, poll_timeout(wait_ms)) };
    if rc < 0 {
        let err = io::Error::last_os_error();
        // A signal ended the wait early: nothing is readable, and the caller waits again.
        return if err.kind() == io::ErrorKind::Interrupted {
            Ok(Ready {
                link: false,
                woken: false,
            })
        } else {
            Err(err)
        };
    }
    Ok(Ready {
        link: fds[0].revents != 0,
        woken: fds[1].revents != 0,
    })
}

#[cfg(windows)]
fn poll_ready(link: Handle, wake: Handle, wait_ms: Option<u64>) -> io::Result<Ready> {
    use windows_sys::Win32::Networking::WinSock::{WSAPoll, POLLRDNORM, SOCKET_ERROR, WSAPOLLFD};
    let mut fds = [
        WSAPOLLFD {
            fd: link as usize,
            events: POLLRDNORM,
            revents: 0,
        },
        WSAPOLLFD {
            fd: wake as usize,
            events: POLLRDNORM,
            revents: 0,
        },
    ];
    // SAFETY: `fds` holds two initialised entries and outlives the call, which writes only their
    // `revents`.
    let rc = unsafe { WSAPoll(fds.as_mut_ptr(), 2, poll_timeout(wait_ms)) };
    if rc == SOCKET_ERROR {
        return Err(io::Error::last_os_error());
    }
    Ok(Ready {
        link: fds[0].revents != 0,
        woken: fds[1].revents != 0,
    })
}

/// The end of one wait: an instant, or none for a wait with no bound. A bound too far to reckon
/// is none.
struct Bound(Option<Instant>);

impl Bound {
    fn new(wait_ms: Option<u64>) -> Self {
        Self(wait_ms.and_then(|ms| Instant::now().checked_add(Duration::from_millis(ms))))
    }

    /// What is left of it in milliseconds, rounded up so that a poll does not end before it.
    fn left_ms(&self) -> Option<u64> {
        self.0.map(|at| {
            let left = at.saturating_duration_since(Instant::now());
            u64::try_from(left.as_micros().div_ceil(1000)).unwrap_or(u64::MAX)
        })
    }

    fn passed(&self) -> bool {
        self.0.is_some_and(|at| Instant::now() >= at)
    }
}

/// What one poll of a link beside its waker came to.
enum Polled {
    /// The link's socket is readable.
    Readable,
    /// The wait is over with nothing to read: the link was woken.
    Woken,
    /// The wait is over with nothing to read: its bound passed.
    Bound,
    /// Ended early by a signal: wait again for what is left of the bound.
    Again,
    /// The poll itself failed.
    Failed,
}

/// The receiving end of a link's waker: a loopback UDP socket only its [`LinkWaker`] sends to, one
/// datagram a wake. A socket and not an event descriptor, so that one shape polls on every host.
struct Wake {
    socket: UdpSocket,
    waker: LinkWaker,
}

impl Wake {
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: the waker's own loopback pair, bound to 127.0.0.1 and
    // connected to each other, which carries one byte a wake between two threads of this
    // process and no peer's traffic; no locator names it, so it has no option to apply.
    fn new() -> io::Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        sender.connect(socket.local_addr()?)?;
        socket.connect(sender.local_addr()?)?;
        socket.set_nonblocking(true)?;
        sender.set_nonblocking(true)?;
        Ok(Self {
            socket,
            waker: LinkWaker {
                socket: Arc::new(sender),
            },
        })
    }

    /// Take every wake sent so far, so that the next wait lasts until the next one.
    fn clear(&self) {
        let mut byte = [0u8; 1];
        // The socket does not block: the read that finds no wake left ends the loop.
        while self.socket.recv(&mut byte).is_ok() {}
    }

    /// Poll `link` beside this waker for what is left of `bound`.
    fn poll_with(&self, link: Handle, bound: &Bound) -> Polled {
        match poll_ready(link, handle_of(&self.socket), bound.left_ms()) {
            Err(_) => Polled::Failed,
            Ok(ready) if ready.woken => {
                self.clear();
                Polled::Woken
            }
            Ok(ready) if ready.link => Polled::Readable,
            Ok(_) if bound.passed() => Polled::Bound,
            Ok(_) => Polled::Again,
        }
    }
}

/// What ends a face's wait from any thread: [`Self::wake`] ends the wait that is running, or else
/// the next one, at once. Its clones wake the same link.
#[derive(Clone)]
pub struct LinkWaker {
    socket: Arc<UdpSocket>,
}

impl LinkWaker {
    /// End the link's wait.
    pub fn wake(&self) {
        // A send the full socket buffer refuses finds wakes there still to be taken, each of
        // which ends the wait as this one would.
        let _ = self.socket.send(&[1]);
    }
}

/// A stream link a face's thread reads (TCP): each unit one batch, its two-byte length prefix
/// taken off. What a read brings beyond the unit it completes is kept, and the next wait hands
/// the unit it holds before it polls.
pub struct StreamLink {
    stream: TcpStream,
    wake: Wake,
    /// What was read and not yet handed is `buf[start..end]`.
    buf: Box<[u8]>,
    start: usize,
    end: usize,
}

impl StreamLink {
    /// The link over `stream`, connected and in blocking mode (a writer may hold a clone of it),
    /// with a waker of its own.
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        Ok(Self {
            stream,
            wake: Wake::new()?,
            // Two units' room: what is left of one when a read fills the buffer is less than a
            // unit, so moving it to the front always leaves room for the next read.
            buf: vec![0u8; 2 * STREAM_UNIT_MAX].into_boxed_slice(),
            start: 0,
            end: 0,
        })
    }

    /// The link over `stream`, holding `held` as bytes already read: what the reader that read
    /// the stream before held past the last unit it handed (a handshake's read can bring in the
    /// peer's first batch), which the next waits hand before they poll. `held` is at most one
    /// unit and what was read past it. The stream may be in either mode: a read the poll sent to
    /// finds nothing on a non-blocking one and the wait polls again.
    pub fn with_held(stream: TcpStream, held: &[u8]) -> io::Result<Self> {
        let mut link = Self::new(stream)?;
        let Some(room) = link.buf.get_mut(..held.len()) else {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        };
        room.copy_from_slice(held);
        link.end = held.len();
        Ok(link)
    }

    /// What ends this link's waits from another thread.
    pub fn waker(&self) -> LinkWaker {
        self.wake.waker.clone()
    }

    /// The next whole unit among the bytes read, its prefix taken off.
    fn next_unit(&mut self) -> Option<RxFrame> {
        let held = &self.buf[self.start..self.end];
        if held.len() < 2 {
            return None;
        }
        let len = usize::from(u16::from_le_bytes([held[0], held[1]]));
        let unit = held.get(2..2 + len)?.to_vec();
        self.start += 2 + len;
        if self.start == self.end {
            self.start = 0;
            self.end = 0;
        }
        Some(RxFrame::new(unit))
    }

    /// One read of the stream, once a poll said it is readable.
    fn fill(&mut self) -> Result<(), LostCause> {
        if self.end == self.buf.len() {
            self.buf.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        match self.stream.read(&mut self.buf[self.end..]) {
            Ok(0) => Err(LostCause::PeerClosed),
            Ok(read) => {
                self.end += read;
                Ok(())
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) =>
            {
                Ok(())
            }
            Err(error) => Err(crate::lost_of_io(&error)),
        }
    }
}

impl BlockingLink for StreamLink {
    fn wait_unit(&mut self, wait_ms: Option<u64>) -> Waited {
        let bound = Bound::new(wait_ms);
        loop {
            if let Some(unit) = self.next_unit() {
                return Waited::Unit(unit);
            }
            match self.wake.poll_with(handle_of(&self.stream), &bound) {
                Polled::Readable => {
                    if let Err(cause) = self.fill() {
                        return Waited::Lost(cause);
                    }
                }
                Polled::Again => {}
                Polled::Woken => return Waited::Woken,
                Polled::Bound => return Waited::Bound,
                Polled::Failed => return Waited::Lost(LostCause::OsError(0)),
            }
        }
    }
}

/// The link a pumped face's thread reads, whichever its kind.
pub enum FaceLink {
    /// A stream (TCP).
    Stream(StreamLink),
    /// A datagram link (UDP).
    Datagram(DatagramLink),
}

impl FaceLink {
    /// What ends this link's waits from another thread.
    pub fn waker(&self) -> LinkWaker {
        match self {
            Self::Stream(link) => link.waker(),
            Self::Datagram(link) => link.waker(),
        }
    }
}

impl BlockingLink for FaceLink {
    fn wait_unit(&mut self, wait_ms: Option<u64>) -> Waited {
        match self {
            Self::Stream(link) => link.wait_unit(wait_ms),
            Self::Datagram(link) => link.wait_unit(wait_ms),
        }
    }
}

/// A datagram link a face's thread reads (UDP), its socket connected to its one peer: each unit
/// one datagram.
pub struct DatagramLink {
    socket: UdpSocket,
    wake: Wake,
    buf: Box<[u8]>,
    /// Whether the link's writer found a write it could not make, which loses the link: asked
    /// at each turn of a wait, and none for a link whose writer reports nothing here.
    faulted: Option<Box<dyn Fn() -> bool + Send>>,
}

impl DatagramLink {
    /// The link over `socket`, connected to its peer and in blocking mode, with a waker of its
    /// own.
    pub fn new(socket: UdpSocket) -> io::Result<Self> {
        Ok(Self {
            socket,
            wake: Wake::new()?,
            buf: vec![0u8; DATAGRAM_MAX].into_boxed_slice(),
            faulted: None,
        })
    }

    /// The link, lost at the first turn of a wait that finds `faulted` true: what its writer
    /// says of a write it could not make (`crate::udp_pipeline::DatagramWriteWatch`).
    pub fn watching(mut self, faulted: impl Fn() -> bool + Send + 'static) -> Self {
        self.faulted = Some(Box::new(faulted));
        self
    }

    /// What ends this link's waits from another thread.
    pub fn waker(&self) -> LinkWaker {
        self.wake.waker.clone()
    }
}

impl BlockingLink for DatagramLink {
    fn wait_unit(&mut self, wait_ms: Option<u64>) -> Waited {
        let bound = Bound::new(wait_ms);
        loop {
            if self.faulted.as_ref().is_some_and(|faulted| faulted()) {
                return Waited::Lost(LostCause::OsError(0));
            }
            match self.wake.poll_with(handle_of(&self.socket), &bound) {
                Polled::Readable => match self.socket.recv(&mut self.buf) {
                    Ok(read) => return Waited::Unit(RxFrame::new(self.buf[..read].to_vec())),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    // A connected socket is told its peer's port is closed.
                    Err(err)
                        if matches!(
                            err.kind(),
                            io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset
                        ) =>
                    {
                        return Waited::Lost(LostCause::PeerClosed);
                    }
                    Err(error) => return Waited::Lost(crate::lost_of_io(&error)),
                },
                Polled::Again => {}
                Polled::Woken => return Waited::Woken,
                Polled::Bound => return Waited::Bound,
                Polled::Failed => return Waited::Lost(LostCause::OsError(0)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// A connected stream link and the peer's end of its stream.
    fn stream_pair() -> (StreamLink, TcpStream) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
        let peer = TcpStream::connect(listener.local_addr().expect("its address"))
            .expect("the loopback connects");
        let (accepted, _) = listener.accept().expect("the connection is accepted");
        (StreamLink::new(accepted).expect("a waker"), peer)
    }

    /// The bytes of the unit a wait handed, or what it handed instead.
    fn unit_of(waited: Waited) -> Vec<u8> {
        match waited {
            Waited::Unit(frame) => frame.bytes.as_slice().to_vec(),
            Waited::Woken => panic!("the wait was woken with no unit"),
            Waited::Bound => panic!("the wait reached its bound with no unit"),
            Waited::Lost(cause) => panic!("the link was lost: {cause:?}"),
        }
    }

    /// Read the stream, each read once a poll with no bound says it is readable, until `held`
    /// bytes are read and not handed: what the peer wrote has arrived, whenever the host
    /// delivers it.
    fn read_until_held(link: &mut StreamLink, held: usize) {
        while link.end - link.start < held {
            match link
                .wake
                .poll_with(handle_of(&link.stream), &Bound::new(None))
            {
                Polled::Readable => link.fill().expect("the stream stays open"),
                Polled::Again => {}
                Polled::Woken | Polled::Bound | Polled::Failed => {
                    panic!("a poll with no bound and no wake ends only readable")
                }
            }
        }
    }

    /// A link handed the bytes another reader held past its last unit hands them first: a whole
    /// unit with no poll, then the unit they began, once the peer's write ends it. Red on a link
    /// that drops what it was handed (the first wait, bounded by 0, would end at its bound) or
    /// reads the stream before it (the second unit would lose its start).
    #[test]
    fn the_bytes_held_before_the_hand_over_are_handed_first() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
        let mut peer = TcpStream::connect(listener.local_addr().expect("its address"))
            .expect("the loopback connects");
        let (accepted, _) = listener.accept().expect("the connection is accepted");
        let mut link = StreamLink::with_held(accepted, &[2, 0, 7, 8, 3, 0, 1]).expect("a waker");
        assert_eq!(unit_of(link.wait_unit(Some(0))), vec![7, 8]);
        peer.write_all(&[2, 3])
            .expect("the rest of the second unit");
        assert_eq!(unit_of(link.wait_unit(None)), vec![1, 2, 3]);
    }

    /// Two units read together are handed one a wait, each without its prefix, the second with
    /// no poll. Red on a unit handed with its prefix, or on a wait that polls before it hands a
    /// unit it holds (the second wait, bounded by 0, would end at its bound).
    #[test]
    fn units_read_together_are_handed_one_a_wait_without_their_prefix() {
        let (mut link, _peer) = stream_pair();
        let read = [2u8, 0, 7, 8, 1, 0, 9];
        link.buf[..read.len()].copy_from_slice(&read);
        link.end = read.len();
        assert_eq!(unit_of(link.wait_unit(Some(0))), vec![7, 8]);
        assert_eq!(unit_of(link.wait_unit(Some(0))), vec![9]);
        assert_eq!((link.start, link.end), (0, 0), "nothing is left held");
    }

    /// A unit cut across two writes is handed once its last byte is read, and a wait that holds
    /// only its start ends at its bound with no unit. Each half is read before the test goes on,
    /// so the order does not rest on the host's delivery. Red on a unit handed before it is whole
    /// (the bounded wait would hand `[1, 2]`).
    #[test]
    fn a_unit_cut_across_two_writes_is_handed_whole() {
        let (mut link, mut peer) = stream_pair();
        peer.write_all(&[5, 0, 1, 2])
            .expect("the first half is written");
        read_until_held(&mut link, 4);
        assert!(matches!(link.wait_unit(Some(0)), Waited::Bound));
        peer.write_all(&[3, 4, 5])
            .expect("the second half is written");
        assert_eq!(unit_of(link.wait_unit(None)), vec![1, 2, 3, 4, 5]);
    }

    /// A wait with nothing to read and no wake ends for its bound, and says so. Red on a wait
    /// that ignores its bound (it would not return) or reports the bound as a wake.
    #[test]
    fn a_wait_with_nothing_to_read_ends_at_its_bound() {
        let (mut link, _peer) = stream_pair();
        assert!(matches!(link.wait_unit(Some(30)), Waited::Bound));
    }

    /// A wake sent before a wait with no bound ends it as woken, and once taken does not end
    /// the next wait, which ends at its bound. Red on a wait that does not poll the waker (the
    /// first wait would not return), or a woken wait that leaves the wake to end the next one
    /// too (the second wait would say woken).
    #[test]
    fn a_wake_ends_the_wait_at_once() {
        let (mut link, _peer) = stream_pair();
        link.waker().wake();
        assert!(matches!(link.wait_unit(None), Waited::Woken));
        assert!(matches!(link.wait_unit(Some(0)), Waited::Bound));
    }

    /// A wake from another thread ends a wait with no bound, whether it is sent while the wait
    /// runs or before it begins. Red on a waker whose wake another thread cannot send.
    #[test]
    fn a_wake_from_another_thread_ends_the_wait() {
        let (mut link, _peer) = stream_pair();
        let waker = link.waker();
        let from_another_thread = std::thread::spawn(move || waker.wake());
        assert!(matches!(link.wait_unit(None), Waited::Woken));
        from_another_thread.join().expect("the waking thread ends");
    }

    /// A peer that closes its stream loses the link. Red on a read of nothing taken for a wait
    /// that found nothing (the wait with no bound would not return).
    #[test]
    fn a_peer_closing_its_stream_loses_the_link() {
        let (mut link, peer) = stream_pair();
        drop(peer);
        assert!(matches!(
            link.wait_unit(None),
            Waited::Lost(LostCause::PeerClosed)
        ));
    }

    /// A datagram is handed whole as one unit. Red on a datagram link that frames what it reads.
    #[test]
    fn a_datagram_is_handed_whole_as_one_unit() {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
        let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
        socket
            .connect(peer.local_addr().expect("its address"))
            .expect("connected to the peer");
        peer.connect(socket.local_addr().expect("its address"))
            .expect("connected to the link");
        let mut link = DatagramLink::new(socket).expect("a waker");
        peer.send(&[2, 0, 7, 8]).expect("the datagram is sent");
        assert_eq!(unit_of(link.wait_unit(None)), vec![2, 0, 7, 8]);
    }

    /// A link whose writer says a write failed is lost at its next wait, before it hands a
    /// datagram that waits to be read; one whose writer says nothing hands it. Red on a wait that
    /// does not ask the writer (the first wait would hand the datagram).
    #[test]
    fn a_link_whose_writer_failed_is_lost_at_its_next_wait() {
        let pair = || {
            let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
            let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
            socket
                .connect(peer.local_addr().expect("its address"))
                .expect("connected to the peer");
            peer.connect(socket.local_addr().expect("its address"))
                .expect("connected to the link");
            peer.send(&[1]).expect("the datagram is sent");
            (socket, peer)
        };
        let (socket, _peer) = pair();
        let mut failed = DatagramLink::new(socket)
            .expect("a waker")
            .watching(|| true);
        assert!(matches!(
            failed.wait_unit(None),
            Waited::Lost(LostCause::OsError(_))
        ));
        let (socket, _peer) = pair();
        let mut sound = DatagramLink::new(socket)
            .expect("a waker")
            .watching(|| false);
        assert_eq!(unit_of(sound.wait_unit(None)), vec![1]);
    }
}
