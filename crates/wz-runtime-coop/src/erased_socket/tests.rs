// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use super::*;
use core::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;
use std::vec::Vec;

use crate::session_drive::LinkProto;

/// What a hold of a type its place names answers: the holder.
const HELD: &str = "the place holds the socket's type";

/// What the test sockets were asked, in order, by the name of the socket asked.
type Journal = Rc<RefCell<Vec<(&'static str, &'static str)>>>;

use core::cell::RefCell;

/// The right to read the socket a test holds alone.
fn own() -> crate::read_right::ReadRight<'static> {
    // SAFETY: made for one read of the test's own socket, over before the next is made.
    unsafe { crate::read_right::ReadRight::of_one_socket() }
}

fn at(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

/// A datagram its stack refused alone is told as no room to send where that is why, whatever number
/// the stack said it by, and as the number is read for any other loss; one with no number is told
/// as such. Turned red by a want of room told by the number alone, which no table reads as one.
#[cfg(feature = "call-cause")]
#[test]
fn a_datagram_refused_alone_is_told_by_its_loss_and_its_number() {
    use wz_session_core::link::LinkCause;
    let room = |native| LinkCause::new(LinkCauseKind::SendRoom, native);
    assert_eq!(refused_for(DatagramLoss::NoRoom, Some(105)), room(105));
    assert_eq!(refused_for(DatagramLoss::NoRoom, None), room(0));
    for loss in [DatagramLoss::Oversize, DatagramLoss::Refused] {
        for code in [90, 101, 113] {
            assert_eq!(refused_for(loss, Some(code)), LinkCause::of_os_error(code));
        }
        assert_eq!(
            refused_for(loss, None),
            LinkCause::new(LinkCauseKind::Other, 0)
        );
    }
}

/// A stream socket that writes down every call it is asked and how often it is dropped, and
/// answers each read with its own mark.
struct Probe {
    name: &'static str,
    mark: u8,
    journal: Journal,
    drops: Rc<Cell<u32>>,
    made: bool,
}

impl Probe {
    fn new(name: &'static str, mark: u8, journal: &Journal, drops: &Rc<Cell<u32>>) -> Self {
        Self {
            name,
            mark,
            journal: journal.clone(),
            drops: drops.clone(),
            made: false,
        }
    }

    fn note(&self, call: &'static str) {
        self.journal.borrow_mut().push((self.name, call));
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

/// A failure the stream names as the host's number 7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Broken;

impl StreamSocket for Probe {
    type Error = Broken;
    type Carried = crate::erased_socket::Present;

    const WRITES_NOW: bool = true;

    fn lost_cause_of(_error: &Broken) -> LostCause {
        LostCause::OsError(7)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: at(u16::from(self.mark)),
            peer: at(7447),
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
        self.note("write");
        if bytes.is_empty() {
            return Err(Broken);
        }
        Ok(bytes.len().min(usize::from(self.mark)))
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        self.note("wait_readable");
    }

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, Broken> {
        self.note("try_read");
        match buf.first_mut() {
            Some(first) => {
                *first = self.mark;
                Ok(Some(1))
            }
            None => Ok(None),
        }
    }

    fn connected(&mut self) -> Result<bool, Broken> {
        let was = self.made;
        self.made = true;
        Ok(was)
    }

    fn shutdown(&self) {
        self.note("shutdown");
    }

    fn holds_sent(&self) -> bool {
        false
    }

    fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        Some(crate::session_drive::PeerCounts {
            acked: 7,
            came: 9,
            held: 5,
        })
    }
}

/// A datagram socket that writes down every call and answers each receive with its own mark.
struct Port {
    name: &'static str,
    mark: u8,
    journal: Journal,
    drops: Rc<Cell<u32>>,
}

impl Drop for Port {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

impl DatagramSocket for Port {
    type Error = Broken;
    type Carried = crate::erased_socket::Present;

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Waits = crate::session_drive::NoWaits;

    const CAN_SET_RECEIVE_TIMEOUT: bool = true;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Broken> {
        Err(Broken)
    }

    fn local(&self) -> SocketAddr {
        at(u16::from(self.mark))
    }

    fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), Broken> {
        self.journal.borrow_mut().push((self.name, "send_to"));
        if bytes.is_empty() {
            Err(Broken)
        } else {
            Ok(())
        }
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        self.journal.borrow_mut().push((self.name, "wait_readable"));
    }

    fn times_out(&self) -> bool {
        true
    }

    fn recv_waiting_by(
        &self,
        right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Broken> {
        self.try_recv_by(right, buf)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Broken> {
        self.journal.borrow_mut().push((self.name, "try_recv"));
        match buf.first_mut() {
            Some(first) => {
                *first = self.mark;
                Ok(Some(Received::whole(1, at(9000))))
            }
            None => Err(Broken),
        }
    }

    // Under way while its mark is even, made while it is odd, and failed at 0.
    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, Broken> {
        self.journal.borrow_mut().push((self.name, "sealed"));
        match self.mark {
            0 => Err(Broken),
            mark => Ok(mark % 2 == 1),
        }
    }

    #[cfg(feature = "dtls")]
    fn unsealed_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::PeerClosed
    }

    fn lost_cause_of(_: &Broken) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &Broken) -> Option<crate::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// A second datagram socket type, which a stack's place holds beside [`Port`] as its sealed one:
/// only its type is read.
enum SealedPort {}

impl DatagramSocket for SealedPort {
    type Error = Broken;
    type Carried = crate::erased_socket::Present;

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Waits = crate::session_drive::NoWaits;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Broken> {
        Err(Broken)
    }

    fn local(&self) -> SocketAddr {
        match *self {}
    }

    fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), Broken> {
        match *self {}
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        match *self {}
    }

    fn times_out(&self) -> bool {
        match *self {}
    }

    fn recv_waiting_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, Broken> {
        match *self {}
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, Broken> {
        match *self {}
    }

    fn lost_cause_of(_: &Broken) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &Broken) -> Option<crate::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        match *self {}
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        match *self {}
    }
}

fn port(name: &'static str, mark: u8, journal: &Journal, drops: &Rc<Cell<u32>>) -> Port {
    Port {
        name,
        mark,
        journal: journal.clone(),
        drops: drops.clone(),
    }
}

/// Every test's place: room for either test socket, as a composer states it.
type Place = OneOf<OneStream<Probe>, OneDatagram<Port>>;

/// A place laid out as `T` that holds no socket: what a test of a place's layout alone names.
struct Laid<T>(#[allow(dead_code)] T);

impl<T: 'static> PlacedSockets for Laid<T> {
    const TYPES: u8 = 0;
    type Datagrams = Present;
    type Streams = Present;

    fn rank_of(_: TypeId, _: Flow) -> Option<u8> {
        None
    }

    fn with_table<W: Side, R>(_: u8, f: impl FnOnce(&'static SocketOps) -> R) -> R {
        f(SocketOps::stream::<NoStream>())
    }
}

/// A socket held is dropped once, when its place goes, by the table of its own type: a stream
/// and a datagram socket each, and neither by the other's. Turned red by a drop the table does
/// not make (a socket leaked) or one made twice.
#[test]
fn a_socket_is_dropped_once_by_the_table_of_its_type() {
    let journal = Journal::default();
    let (stream_drops, port_drops) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let stream =
        ErasedSocket::<Place>::stream(Probe::new("a", 3, &journal, &stream_drops)).expect(HELD);
    let datagram =
        ErasedSocket::<Place>::datagram(port("p", 4, &journal, &port_drops)).expect(HELD);
    assert_eq!(
        (stream_drops.get(), port_drops.get()),
        (0, 0),
        "held, not dropped"
    );
    drop(stream);
    assert_eq!((stream_drops.get(), port_drops.get()), (1, 0));
    drop(datagram);
    assert_eq!((stream_drops.get(), port_drops.get()), (1, 1));
}

/// Each call reaches the socket its place was made for: two stream sockets of one type and a
/// datagram socket, asked in turn, each answer the socket's own and each call written down under
/// its name. Turned red by a table that reads another socket's words, or a call forwarded to
/// another of the trait's.
#[test]
fn each_call_reaches_the_socket_it_was_made_for() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let mut a = ErasedSocket::<Place>::stream(Probe::new("a", 3, &journal, &drops)).expect(HELD);
    let b = ErasedSocket::<Place>::stream(Probe::new("b", 5, &journal, &drops)).expect(HELD);
    let p = ErasedSocket::<Place>::datagram(port("p", 9, &journal, &drops)).expect(HELD);
    assert_eq!((a.flow(), p.flow()), (Flow::Stream, Flow::Datagram));

    assert_eq!(a.write(b"0123456789"), Ok(3));
    assert_eq!(b.write(b"0123456789"), Ok(5));
    let mut buf = [0u8; 4];
    assert_eq!(b.try_read_by(own(), &mut buf), Ok(Some(1)));
    assert_eq!(buf[0], 5);
    a.wait_readable(1);
    b.shutdown();
    assert!(matches!(
        a.ends(),
        Some(StreamEnds::Ip { local, .. }) if local == at(3)
    ));
    assert_eq!(a.connected(), Ok(false), "not made before it was asked");
    assert_eq!(
        a.connected(),
        Ok(true),
        "the socket's own state, written in place"
    );

    assert_eq!(p.local(), Some(at(9)));
    assert_eq!(p.send_to(at(1), b"x"), Ok(()));
    assert_eq!(
        p.try_recv_by(own(), &mut buf),
        Ok(Some(Received::whole(1, at(9000))))
    );
    assert_eq!(buf[0], 9);
    p.wait_readable(1);
    assert!(p.times_out() && p.can_set_receive_timeout());
    assert!(a.writes_now() && !p.writes_now());
    assert!(!a.completes_into_buffer());
    assert!(
        a.close_with_unread_resets() && !p.close_with_unread_resets(),
        "a stream says its close resets as its type says, and a datagram socket has none"
    );
    assert!(
        !a.holds_sent() && p.holds_sent(),
        "a stream says what its stack holds as its type says"
    );
    assert_eq!(
        (a.peer_counts(), p.peer_counts()),
        (
            Some(crate::session_drive::PeerCounts {
                acked: 7,
                came: 9,
                held: 5
            }),
            None
        ),
        "a stream says what its stack counts of its peer as its type says"
    );

    assert_eq!(
        *journal.borrow(),
        [
            ("a", "write"),
            ("b", "write"),
            ("b", "try_read"),
            ("a", "wait_readable"),
            ("b", "shutdown"),
            ("p", "send_to"),
            ("p", "try_recv"),
            ("p", "wait_readable"),
        ]
    );
}

/// A datagram socket is asked whether it carries the session's datagrams yet, its answer and its
/// failure handed on as its own, and a stream answers made without a call of its socket. Turned
/// red by a table that answers for the datagram socket without asking it (`no_seal` in
/// `DatagramTable::OPS`), or that asks a stream's socket.
#[cfg(feature = "dtls")]
#[test]
fn a_datagram_socket_says_whether_it_is_sealed_and_a_stream_is_made() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let under_way = ErasedSocket::<Place>::datagram(port("u", 2, &journal, &drops)).expect(HELD);
    let made = ErasedSocket::<Place>::datagram(port("m", 3, &journal, &drops)).expect(HELD);
    let failed = ErasedSocket::<Place>::datagram(port("f", 0, &journal, &drops)).expect(HELD);
    let stream = ErasedSocket::<Place>::stream(Probe::new("s", 4, &journal, &drops)).expect(HELD);
    assert_eq!(under_way.sealed(), Ok(false));
    assert_eq!(made.sealed(), Ok(true));
    assert_eq!(
        failed.sealed(),
        Err(SocketFault {
            lost: Some(wz_session_core::link::LostCause::PeerClosed),
            lost_datagram: None,
        }),
        "why its own layer was not made, which ends no link that stands"
    );
    assert_eq!(stream.sealed(), Ok(true));
    assert_eq!(
        *journal.borrow(),
        [("u", "sealed"), ("m", "sealed"), ("f", "sealed")]
    );
}

/// A posted read or receive of a socket that reads in the call is its read of what is queued,
/// and none stands posted after it, as the traits provide, in a build with `posted-reads` and
/// in one without, where the table carries no posted call. Turned red by a posted read that
/// reaches another call of the socket, or a socket answered as one that completes into the
/// buffer.
#[test]
fn a_socket_that_reads_in_the_call_posts_nothing() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let a = ErasedSocket::<Place>::stream(Probe::new("a", 3, &journal, &drops)).expect(HELD);
    let p = ErasedSocket::<Place>::datagram(port("p", 9, &journal, &drops)).expect(HELD);
    let mut buf = [0u8; 4];
    // SAFETY: the socket reads in the call, so no read stays posted into `buf`.
    assert_eq!(unsafe { a.read_posted_by(own(), &mut buf) }, Ok(Some(1)));
    assert_eq!(buf[0], 3);
    // SAFETY: as above, for a receive.
    assert_eq!(
        unsafe { p.recv_posted_by(own(), &mut buf) },
        Ok(Some(Received::whole(1, at(9000))))
    );
    assert_eq!(buf[0], 9);
    assert_eq!(
        (a.posted_read(), p.posted_read()),
        (PostedRead::None, PostedRead::None)
    );
    assert!(!a.completes_into_buffer() && !p.completes_into_buffer());
    assert_eq!(*journal.borrow(), [("a", "try_read"), ("p", "try_recv")]);
}

/// A posted write of a stream that writes in the call is its write, answered as taken, and nothing
/// stands for it to end, as the trait provides, in a build with `posted-writes` and in one without,
/// where the table carries no posted call. Turned red by a posted write that reaches another call
/// of the socket, a stream answered as one whose writes complete from the buffer, or one whose
/// posted write answers that it stands.
#[test]
fn a_stream_that_writes_in_the_call_leaves_nothing_standing() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let a = ErasedSocket::<Place>::stream(Probe::new("a", 3, &journal, &drops)).expect(HELD);
    let p = ErasedSocket::<Place>::datagram(port("p", 9, &journal, &drops)).expect(HELD);
    // SAFETY: the stream writes in the call, so no write stands on the bytes.
    assert_eq!(unsafe { a.write_posted(b"hello") }, Ok(Some(3)));
    assert!(
        a.end_posted_write() && p.end_posted_write(),
        "nothing stands"
    );
    assert!(!a.completes_from_buffer() && !p.completes_from_buffer());
    assert_eq!(*journal.borrow(), [("a", "write")]);
}

/// A socket's failure is the link's as the socket names it: a stream's always ends the link, for
/// the cause the stream gives; a datagram socket's ends none unless the socket says so. A call of
/// the other flow's is refused and reaches no socket. Turned red by a fault read without the
/// socket's `lost_cause_of`, or a stream's call answered by a datagram socket.
#[test]
fn a_failure_carries_the_cause_its_socket_names_and_the_other_flow_is_refused() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let stream = ErasedSocket::<Place>::stream(Probe::new("a", 3, &journal, &drops)).expect(HELD);
    let datagram = ErasedSocket::<Place>::datagram(port("p", 4, &journal, &drops)).expect(HELD);
    assert_eq!(
        stream.write(b""),
        Err(SocketFault {
            lost: Some(LostCause::OsError(7)),
            lost_datagram: None,
        })
    );
    // Why it ends is the word of the socket's own layer where a build holds one that has a word.
    let ended = if cfg!(feature = "dtls") {
        LostCause::PeerClosed
    } else {
        LostCause::OsError(0)
    };
    assert_eq!(
        datagram.send_to(at(1), b""),
        Err(SocketFault {
            lost: Some(ended),
            lost_datagram: None,
        }),
        "a send that lost no datagram alone ends its link"
    );
    journal.borrow_mut().clear();

    assert_eq!(datagram.write(b"x"), Err(SocketFault::WRONG_FLOW));
    assert_eq!(
        datagram.try_read_by(own(), &mut [0u8; 1]),
        Err(SocketFault::WRONG_FLOW)
    );
    assert!(datagram.ends().is_none());
    assert_eq!(stream.send_to(at(1), b"x"), Err(SocketFault::WRONG_FLOW));
    assert_eq!(
        stream.try_recv_by(own(), &mut [0u8; 1]),
        Err(SocketFault::WRONG_FLOW)
    );
    assert!(stream.local().is_none() && !stream.times_out());
    assert!(journal.borrow().is_empty(), "no socket was asked");
}

/// A datagram socket that does not lend its datagrams where it queued them is asked no lend: its
/// table refuses the lend as it refuses a call of the other flow's, and the socket's provided lend,
/// which would answer that nothing is queued, is not reached. Turned red by a table that names the
/// socket's own lend whatever the socket says of lending.
#[test]
fn a_datagram_socket_that_does_not_lend_is_asked_no_lend() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let datagram = ErasedSocket::<Place>::datagram(port("p", 4, &journal, &drops)).expect(HELD);
    assert!(!datagram.lends_in_place());
    assert_eq!(
        datagram.lend_recv(OnDatagram::new(&mut |_: &[u8], _: SocketAddr| true)),
        Err(SocketFault::WRONG_FLOW)
    );
}

/// A serial line that writes down every call, takes at most `room` bytes a write and fails a
/// write of nothing.
#[cfg(feature = "serial")]
struct Line {
    journal: Journal,
    drops: Rc<Cell<u32>>,
    room: usize,
}

#[cfg(feature = "serial")]
impl Drop for Line {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

#[cfg(feature = "serial")]
impl crate::serial_link::SerialDevice for Line {
    type Error = Broken;

    fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(5)
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
        self.journal.borrow_mut().push(("line", "write"));
        if bytes.is_empty() {
            return Err(Broken);
        }
        Ok(bytes.len().min(self.room))
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        self.journal.borrow_mut().push(("line", "wait_readable"));
    }

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
        self.journal.borrow_mut().push(("line", "try_read"));
        match buf.first_mut() {
            Some(first) => {
                *first = 0x5a;
                Ok(Some(1))
            }
            None => Ok(None),
        }
    }

    fn discard_queued(&self) -> Result<(), Broken> {
        Ok(())
    }
}

/// A serial line held in its place is a stream of bytes with no connection: its reads and writes
/// reach the line, it names no ends, has nothing to make or end, and a failure ends the link for
/// the cause the line names; it is dropped once. Turned red by a line table that forwards a call
/// to another of the trait's, answers ends, reaches the line on a shutdown, or drops the cause.
#[cfg(feature = "serial")]
#[test]
fn a_serial_line_is_held_as_a_stream_with_no_connection() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let mut line = ErasedSocket::<OneOf<Place, OneLine<Line>>>::line(Line {
        journal: journal.clone(),
        drops: drops.clone(),
        room: 2,
    })
    .expect(HELD);
    assert_eq!(line.flow(), Flow::Line);
    assert_eq!(line.write(b"abc"), Ok(2));
    let mut buf = [0u8; 4];
    assert_eq!(line.try_read_by(own(), &mut buf), Ok(Some(1)));
    assert_eq!(buf[0], 0x5a);
    line.wait_readable(1);
    line.shutdown();
    assert!(line.ends().is_none());
    assert_eq!(
        line.connected(),
        Ok(true),
        "a line has no connection to make"
    );
    assert!(line.writes_now() && !line.completes_into_buffer());
    assert!(
        !line.close_with_unread_resets(),
        "a line has no connection to reset"
    );
    assert_eq!(
        line.write(b""),
        Err(SocketFault {
            lost: Some(LostCause::OsError(5)),
            lost_datagram: None,
        })
    );
    assert_eq!(line.send_to(at(1), b"x"), Err(SocketFault::WRONG_FLOW));
    assert_eq!(
        *journal.borrow(),
        [
            ("line", "write"),
            ("line", "try_read"),
            ("line", "wait_readable"),
            ("line", "write"),
        ]
    );
    assert_eq!(drops.get(), 0, "held, not dropped");
    drop(line);
    assert_eq!(drops.get(), 1);
}

/// A socket fits its place only when it is no longer and no more aligned than the place is: what
/// the place's compile-time check reads. Turned red by a check that reads the length alone.
#[test]
fn a_socket_fits_its_place_only_when_no_longer_and_no_more_aligned() {
    #[repr(align(16))]
    struct Wide(#[allow(dead_code)] u8);
    assert!(ErasedSocket::<Laid<[usize; 2]>>::fits::<[usize; 2]>());
    assert!(!ErasedSocket::<Laid<[usize; 2]>>::fits::<[usize; 3]>());
    assert!(!ErasedSocket::<Laid<[usize; 4]>>::fits::<Wide>());
    assert!(ErasedSocket::<Place>::fits::<Probe>() && ErasedSocket::<Place>::fits::<Port>());
}

/// A socket held with atomic flags may cross threads (`Send` and `Sync`, checked at compile time by
/// the bound below; one held with cells has neither), and a held socket moved with its place, as a
/// value sent to another thread is, is asked there and reaches the socket it was made for.
#[cfg(target_has_atomic = "8")]
#[test]
fn a_socket_held_with_atomic_flags_crosses_threads_and_moves_with_its_place() {
    struct Shared(std::sync::Arc<std::sync::atomic::AtomicU32>);
    impl StreamSocket for Shared {
        type Error = Broken;
        type Carried = crate::erased_socket::Present;
        fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: at(1),
                peer: at(2),
            }
        }
        fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(bytes.len())
        }
        fn wait_readable(&self, _timeout_ms: c_int) {}
        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<usize>, Broken> {
            Ok(None)
        }
        fn shutdown(&self) {}
    }
    fn crosses<T: Send + Sync>() {}
    crosses::<ErasedSocket<Place, AtomicBool>>();

    type Crossing = OneOf<Place, OneStream<Shared>>;
    let writes = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let held = ErasedSocket::<Crossing, AtomicBool>::stream(Shared(writes.clone())).expect(HELD);
    let moved = std::boxed::Box::new(held);
    assert_eq!(moved.write(b"abc"), Ok(3));
    assert_eq!(writes.load(std::sync::atomic::Ordering::Relaxed), 1);
}

/// The place of either of two sockets is as long as the longer and as aligned as the more aligned,
/// no more: each fits it, and a socket a byte longer than the longer, or aligned past both, does
/// not. Turned red by a place that sums its sockets, or that keeps the alignment of the first.
#[test]
fn the_place_of_one_of_two_sockets_is_the_longer_and_the_more_aligned() {
    #[repr(align(16))]
    struct Wide(#[allow(dead_code)] [u8; 16]);
    #[repr(align(32))]
    struct Wider(#[allow(dead_code)] u8);
    type Either = OneOf<Laid<[u8; 40]>, Laid<Wide>>;
    assert_eq!(core::mem::size_of::<Either>(), 48);
    assert_eq!(core::mem::align_of::<Either>(), 16);
    assert!(ErasedSocket::<Either>::fits::<[u8; 40]>() && ErasedSocket::<Either>::fits::<Wide>());
    assert!(ErasedSocket::<Either>::fits::<[u8; 48]>());
    assert!(!ErasedSocket::<Either>::fits::<[u8; 49]>());
    assert!(!ErasedSocket::<Either>::fits::<Wider>());
    assert_eq!(
        core::mem::size_of::<OneOf<[u16; 3], OneOf<[u8; 5], u8>>>(),
        6,
        "a nested place is the longest of the three"
    );
}

/// A stream of another type than [`Probe`], answering as the probe it wraps.
struct Other(Probe);

impl StreamSocket for Other {
    type Error = Broken;
    type Carried = crate::erased_socket::Present;

    fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(0)
    }

    fn ends(&self) -> StreamEnds<'_> {
        self.0.ends()
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
        self.0.write(bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.0.wait_readable(timeout_ms);
    }

    fn try_read_by(
        &self,
        right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, Broken> {
        self.0.try_read_by(right, buf)
    }

    fn shutdown(&self) {
        self.0.shutdown();
    }
}

/// The place of a stack of one datagram socket and one plain stream.
type Fixed = StackSockets<Port, Probe, NoStream>;

/// A stack's place names the one socket type of each flow it holds, its secure channel's where it
/// holds no plain stream, its sealed datagram socket's where it holds no plain one, and none for a
/// flow where it holds two; a union names none, and a holder of either flow reads no type off any
/// place. Turned red by a stack's place that names a socket of a flow where it holds two, by a
/// union that names one, or by a side read off the other flow.
#[test]
fn a_stack_place_names_the_one_socket_of_each_flow_it_holds() {
    type Sealed = StackSockets<Port, NoStream, Probe>;
    type Both = StackSockets<Port, Probe, Other>;
    let names = |one: Option<OneSocket>| -> &'static str {
        match one {
            Some(one) if one.is::<Probe>() => "probe",
            Some(one) if one.is::<Port>() => "port",
            Some(one) if one.is::<SealedPort>() => "sealed",
            Some(_) => "another",
            None => "none",
        }
    };
    assert_eq!(
        (
            names(<Fixed as PlacedSockets>::DATAGRAM),
            names(<Fixed as PlacedSockets>::STREAM)
        ),
        ("port", "probe")
    );
    assert_eq!(names(<Sealed as PlacedSockets>::STREAM), "probe");
    assert_eq!(
        (
            names(<Both as PlacedSockets>::DATAGRAM),
            names(<Both as PlacedSockets>::STREAM)
        ),
        ("port", "none"),
        "two streams are matched by their ranks"
    );
    type Paired = StackSockets<Port, Probe, NoStream, SealedPort>;
    type SealedAlone = StackSockets<NoDatagram, Probe, NoStream, SealedPort>;
    assert_eq!(
        (
            names(<Paired as PlacedSockets>::DATAGRAM),
            names(<SealedAlone as PlacedSockets>::DATAGRAM),
            names(<Paired as PlacedSockets>::STREAM)
        ),
        ("none", "sealed", "probe"),
        "two datagram sockets are matched by their ranks"
    );
    assert_eq!(
        (
            names(<Place as PlacedSockets>::DATAGRAM),
            names(<Place as PlacedSockets>::STREAM)
        ),
        ("none", "none")
    );
}

/// Each socket type of a place has a rank of its own, counted across the places a composer nests,
/// for its own flow alone. Turned red by a rank counted from the wrong place of a union, or one
/// answered for a type of another flow or for a type the place does not hold.
#[test]
fn each_type_of_a_place_has_a_rank_for_its_flow() {
    let rank = |id, flow| <Place as PlacedSockets>::rank_of(id, flow);
    assert_eq!(<Place as PlacedSockets>::TYPES, 8);
    assert_eq!(rank(TypeId::of::<Probe>(), Flow::Stream), Some(2));
    assert_eq!(rank(TypeId::of::<Port>(), Flow::Datagram), Some(4));
    assert_eq!(rank(TypeId::of::<Port>(), Flow::Stream), None);
    assert_eq!(rank(TypeId::of::<Other>(), Flow::Stream), None);
    assert_eq!(
        <Fixed as PlacedSockets>::rank_of(TypeId::of::<Probe>(), Flow::Stream),
        Some(2)
    );
}

/// What a stream holder and a datagram holder of the place `P` answer to the same calls of two
/// test sockets, each answer written down, and how often the sockets were dropped once both
/// holders went.
fn answers<P: PlacedSockets, S: Side, D: Side>() -> (Vec<std::string::String>, Journal, u32) {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let mut answers = Vec::new();
    {
        let mut a = ErasedSocket::<P, Cell<bool>, S>::stream(Probe::new("a", 3, &journal, &drops))
            .expect(HELD);
        let p =
            ErasedSocket::<P, Cell<bool>, D>::datagram(port("p", 9, &journal, &drops)).expect(HELD);
        let mut buf = [0u8; 4];
        answers.push(std::format!("{:?} {:?}", a.flow(), p.flow()));
        answers.push(std::format!("{:?}", a.write(b"0123456789")));
        answers.push(std::format!("{:?}", a.write(b"")));
        answers.push(std::format!(
            "{:?} {}",
            a.try_read_by(own(), &mut buf),
            buf[0]
        ));
        a.wait_readable(1);
        a.shutdown();
        answers.push(std::format!(
            "{}",
            matches!(a.ends(), Some(StreamEnds::Ip { local, .. }) if local == at(3))
        ));
        answers.push(std::format!("{:?} {:?}", a.connected(), a.connected()));
        answers.push(std::format!("{:?}", p.local()));
        answers.push(std::format!("{:?}", p.send_to(at(1), b"x")));
        answers.push(std::format!(
            "{:?} {}",
            p.try_recv_by(own(), &mut buf),
            buf[0]
        ));
        p.wait_readable(1);
        answers.push(std::format!(
            "{} {} {} {}",
            p.times_out(),
            p.can_set_receive_timeout(),
            a.writes_now(),
            p.writes_now()
        ));
    }
    let dropped = drops.get();
    (answers, journal, dropped)
}

/// A holder whose place names its socket's type reads the socket as that type and answers every
/// call as a holder over a composed place, matched by the socket's rank, does, reaching the same methods of the same
/// socket in the same order, and drops each socket once. Turned red by a fixed side that reads its
/// socket through another type's calls or another flow's, by a call forwarded to another of the
/// trait's, or by a drop made twice or never.
#[test]
fn a_holder_of_the_type_its_place_names_answers_as_a_composed_places_holder_does() {
    let (fixed, fixed_journal, fixed_drops) = answers::<Fixed, StreamSide, DatagramSide>();
    let (tabled, tabled_journal, tabled_drops) = answers::<Place, AnySide, AnySide>();
    assert_eq!(fixed, tabled);
    assert_eq!(*fixed_journal.borrow(), *tabled_journal.borrow());
    assert_eq!((fixed_drops, tabled_drops), (2, 2));
    assert_eq!(fixed[0], "Stream Datagram");
    assert_eq!(fixed[1], "Ok(3)");
    assert!(fixed[2].contains("OsError(7)"), "the stream's own cause");
    assert_eq!(fixed[5], "Ok(false) Ok(true)");
    assert_eq!(
        *fixed_journal.borrow(),
        [
            ("a", "write"),
            ("a", "write"),
            ("a", "try_read"),
            ("a", "wait_readable"),
            ("a", "shutdown"),
            ("p", "send_to"),
            ("p", "try_recv"),
            ("p", "wait_readable"),
        ]
    );
}

/// A socket of a type its place does not hold for its flow is refused where it is held, with no
/// panic: no holder, the socket dropped there once and never read, in a place that names one type
/// for the flow and in one that composes several. Turned red by a hold that does not check the
/// type, which would read the socket through another type's calls, or by a refusal that panics or
/// keeps the socket.
#[test]
fn a_socket_of_a_type_its_place_does_not_hold_is_refused_and_dropped() {
    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    let one = ErasedSocket::<Fixed, Cell<bool>, StreamSide>::stream(Other(Probe::new(
        "o", 3, &journal, &drops,
    )));
    assert!(one.is_none());
    assert_eq!(drops.get(), 1);
    let composed = ErasedSocket::<Place>::stream(Other(Probe::new("c", 3, &journal, &drops)));
    assert!(composed.is_none());
    assert_eq!(drops.get(), 2);
    assert!(journal.borrow().is_empty());
}

/// A holder of either flow keeps its socket's rank alone and is read through the view of its
/// socket's flow: each call reaches the socket's own method and each socket is dropped once,
/// whether the place names one type for the flow or holds two of it. Turned red by a view that
/// reads the rank among another flow's types, or by a drop of another rank's type.
#[test]
fn a_holder_of_either_flow_is_read_through_its_sockets_flow() {
    type Both = StackSockets<Port, Probe, Other>;

    let journal = Journal::default();
    let drops = Rc::new(Cell::new(0));
    {
        let held_a =
            ErasedSocket::<Fixed>::stream(Probe::new("a", 3, &journal, &drops)).expect(HELD);
        let held_o =
            ErasedSocket::<Both>::stream(Other(Probe::new("o", 5, &journal, &drops))).expect(HELD);
        let held_p = ErasedSocket::<Fixed>::datagram(port("p", 9, &journal, &drops)).expect(HELD);
        // SAFETY: `held_a` and `held_o` hold streams, `held_p` a datagram socket.
        let (a, o, p) = unsafe {
            (
                held_a.as_side::<StreamSide>(),
                held_o.as_side::<StreamSide>(),
                held_p.as_side::<DatagramSide>(),
            )
        };
        assert_eq!(
            (a.flow(), o.flow(), p.flow()),
            (Flow::Stream, Flow::Stream, Flow::Datagram)
        );
        assert_eq!(a.write(b"0123456789"), Ok(3));
        assert_eq!(o.write(b"0123456789"), Ok(5));
        let mut buf = [0u8; 4];
        assert_eq!(o.try_read_by(own(), &mut buf), Ok(Some(1)));
        assert_eq!(buf[0], 5);
        assert_eq!(p.local(), Some(at(9)));
        assert_eq!(p.send_to(at(1), b"x"), Ok(()));
        assert_eq!(drops.get(), 0, "held, not dropped");
    }
    assert_eq!(
        drops.get(),
        3,
        "each socket dropped once, by the drop its holder kept"
    );
    assert_eq!(
        *journal.borrow(),
        [
            ("a", "write"),
            ("o", "write"),
            ("o", "try_read"),
            ("p", "send_to")
        ]
    );
}
