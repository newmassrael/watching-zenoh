// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lower tester's end of a stream link: the test link (TCP) or the channel of the test
//! management protocol.
//!
//! A message on a link that does not keep message boundaries is read whole by its length
//! ([`Framing`]) and handed on with the instant it arrived, and a message the run sends is
//! written as one write, as the two writes a `split-next-write` of the adapter control port asked
//! for, or in the one write of all those a `join-next-write` named. A thread reads the link, so a message or the link's end is seen at the instant it
//! arrives and not when the run next asks. Every link of an adapter hands what it reads to one
//! channel, each arrival tagged with the link's key, so the adapter waits on all of them at once.
//! A link can be held ([`StreamLink::hold`]): its reader takes nothing more off the socket, so what
//! the implementation writes fills the line, until the hold ends.
//! A link given a tap ([`crate::tap`]) tells it of every read and write as it is made. A link's
//! run can be cancelled ([`crate::cancel`]): the cancel shuts its socket down, which ends a read or
//! a write that waits on the other end.

use std::borrow::Cow;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::cancel::{Cancel, Wake};
use crate::clock::Clock;
use crate::fault::{HostError, Unmade};
use crate::tap::{Carrier, Direction, LinkTap, Tap, TappedLink};

/// How a stream link marks where each message ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// A batch of the test link (B-BATCH-1; the codec document `stream_batch`): its length in two
    /// octets, little-endian, which are part of the message the run decodes.
    Batch,
    /// A message of the test management protocol (`tmp_stream_frame`): its length in four octets,
    /// big-endian, which are the channel's and not the message's, and a body of at most `max`
    /// octets.
    TmpFrame {
        /// The largest body, `tmp.toml`'s `limits.message`.
        max: u32,
    },
}

/// How the implementation ended the link (`link-closed`, `how`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// A read found the end of the stream, between two messages or inside one.
    Eof,
    /// The stack ended the connection abnormally: a reset, or any other error a read gave.
    Reset,
}

/// What a link saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// One message, as the run decodes it: a batch with its length, a TMP message without it.
    Message {
        /// The message's octets.
        octets: Vec<u8>,
        /// The counts of the reads it arrived in, among those a tap of the link is told of.
        pieces: RangeInclusive<u64>,
    },
    /// The implementation ended the link; nothing follows it.
    Closed {
        /// How.
        how: Closed,
    },
    /// A TMP frame stated a body past the channel's bound; the link reads nothing more.
    Overlong {
        /// The body's stated length.
        length: u32,
    },
    /// The implementation sent more than the link hands on ([`HeardBy::most`]); nothing of the
    /// link follows it.
    Overrun {
        /// The most octets it hands on.
        most: usize,
    },
}

/// One thing a link saw, the key of the link that saw it, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// The key the link was made with.
    pub key: usize,
    /// When it was seen, on the clock the link was made with.
    pub at: Duration,
    /// What was seen.
    pub event: LinkEvent,
}

/// What an adapter hears of its links, on the one channel it waits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A link saw something.
    Link(Arrival),
    /// The link of the key could not be made.
    Unmade(usize, Unmade),
    /// The tap refused octets of the link of the key.
    Untapped(usize, HostError),
    /// The host failed a read of the link of the key, which reads nothing more.
    Unread(usize, HostError),
    /// The run was cancelled: nothing arrived, and the wait is over.
    Cancelled,
}

/// The octets a message counts for beside its own, whatever its length: a flood of messages of no
/// octet fills what holds them too.
pub const BESIDE_ITS_OCTETS: usize = 128;

/// Who hears a link.
#[derive(Clone)]
pub struct HeardBy {
    /// The key the link's arrivals are tagged with.
    pub key: usize,
    /// The channel they go to.
    pub events: Sender<Heard>,
    /// The most octets of messages the link hands on in all, each message counted with
    /// [`BESIDE_ITS_OCTETS`].
    ///
    /// The bound is of what the implementation sent and not of what waits to be taken, and passing
    /// it is an arrival in its place among the others ([`LinkEvent::Overrun`]): how fast either end
    /// is changes neither. The link reads on and hands nothing, so the implementation does not find
    /// it full, and no arrival is timed later than it came.
    pub most: usize,
}

/// The arrivals of a link on their way to who hears it.
pub(crate) struct Handing {
    pub(crate) to: HeardBy,
    /// The octets of the messages the link was handed.
    octets: usize,
}

impl Handing {
    pub(crate) fn to(to: HeardBy) -> Self {
        Handing { to, octets: 0 }
    }

    /// Hand on `event`, seen `at`, or in its place that it is more than the link hands on, and
    /// nothing after that. Whether the link is still heard.
    pub(crate) fn hand(&mut self, at: Duration, event: LinkEvent) -> bool {
        let most = self.to.most;
        if self.octets > most {
            return true;
        }
        if let LinkEvent::Message { octets, .. } = &event {
            let counts = octets.len().saturating_add(BESIDE_ITS_OCTETS);
            self.octets = self.octets.saturating_add(counts);
        }
        let event = if self.octets > most {
            LinkEvent::Overrun { most }
        } else {
            event
        };
        let key = self.to.key;
        let arrival = Heard::Link(Arrival { key, at, event });
        self.to.events.send(arrival).is_ok()
    }
}

/// A `split-next-write`: the message leaves as two writes, the first of its first
/// `first_octets` octets, counted from the first length octet, and the second of the rest, `gap`
/// later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Split {
    /// The octets of the first write, which is where the second starts.
    pub first_octets: u16,
    /// The time between the two writes.
    pub gap: Duration,
}

/// Why a write sent nothing, or did not finish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteRefused {
    /// The split asked for a first write of no octet.
    FirstWriteEmpty,
    /// The split asked for a second write of no octet: the message ends within its first.
    SecondWriteEmpty {
        /// The split's first write.
        first_octets: u16,
        /// The octets the message is written as.
        octets: usize,
    },
    /// A TMP message past the channel's bound.
    Overlong {
        /// The message's octets.
        octets: usize,
        /// The bound.
        max: u32,
    },
    /// The run was cancelled before the message was written whole.
    Cancelled,
    /// The socket refused the write.
    Io(HostError),
    /// A split of a message a datagram carries whole.
    Datagram,
    /// The host sent no datagram of the message to the multicast group.
    Ungrouped(HostError),
}

impl fmt::Display for WriteRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteRefused::FirstWriteEmpty => {
                f.write_str("a split whose first write holds no octet")
            }
            WriteRefused::SecondWriteEmpty {
                first_octets,
                octets,
            } => write!(
                f,
                "a split after octet {first_octets} of a message of {octets} octets, whose second \
                 write holds no octet"
            ),
            WriteRefused::Overlong { octets, max } => {
                write!(
                    f,
                    "a message of {octets} octets, past the channel's bound of {max}"
                )
            }
            WriteRefused::Cancelled => {
                f.write_str("the run was cancelled before the message was written whole")
            }
            WriteRefused::Io(error) => write!(f, "the write failed: {error}"),
            WriteRefused::Datagram => f.write_str("a split of a message a datagram carries whole"),
            WriteRefused::Ungrouped(error) => {
                write!(f, "the host sent the group no datagram: {error}")
            }
        }
    }
}

/// A tap, and the link it is told of.
#[derive(Clone)]
pub(crate) struct Tapping {
    tap: Arc<dyn Tap>,
    link: Arc<TappedLink>,
    key: usize,
    events: Sender<Heard>,
}

impl Tapping {
    /// The tap of `tap` on the link `to` hears, that `carrier` carries from `local` to `peer`, and
    /// whose refusals go there too.
    pub(crate) fn on(
        tap: LinkTap,
        carrier: Carrier,
        (local, peer): (SocketAddr, SocketAddr),
        to: &HeardBy,
    ) -> Self {
        Tapping {
            tap: tap.tap,
            link: Arc::new(TappedLink {
                port: tap.port,
                interface: tap.interface,
                carrier,
                local,
                peer,
            }),
            key: to.key,
            events: to.events.clone(),
        }
    }

    pub(crate) fn hand(&self, direction: Direction, at: Duration, octets: &[u8]) {
        self.kept(self.tap.octets(&self.link, direction, at, octets));
    }

    fn ended(&self, at: Duration, how: Closed) {
        self.kept(self.tap.ended(&self.link, at, how));
    }

    fn kept(&self, by_tap: io::Result<()>) {
        if let Err(error) = by_tap {
            let _ = self
                .events
                .send(Heard::Untapped(self.key, HostError::from(error)));
        }
    }
}

/// The reading half of a link: what it reads, the clock it times it by, and its tap.
struct Reading {
    stream: Arc<TcpStream>,
    clock: Arc<dyn Clock>,
    tapping: Option<Tapping>,
    /// When the last read returned. An arrival is timed by the read that completed it, so the
    /// run's instant of a message and the tap's of its last piece are one reading of the clock.
    last_read: Duration,
    /// How many reads gave octets.
    pieces: u64,
}

impl Read for Reading {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = (&*self.stream).read(buf);
        self.last_read = self.clock.elapsed();
        let read = read?;
        if read > 0 {
            self.pieces += 1;
            if let Some(tapping) = &self.tapping {
                tapping.hand(Direction::FromImplementation, self.last_read, &buf[..read]);
            }
        }
        Ok(read)
    }
}

/// Whether a link's reader is held, which it asks before each message.
#[derive(Default)]
struct Hold {
    held: Mutex<bool>,
    ended: Condvar,
    /// The lower tester ends the link itself, so an end the reader finds from then on is no word of
    /// the implementation's.
    ours: AtomicBool,
}

impl Hold {
    fn set(&self, held: bool) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = held;
        self.ended.notify_all();
    }

    /// The lower tester ends the link `stream` of the reader, held or not.
    fn end(&self, stream: &TcpStream) {
        self.ours.store(true, Ordering::SeqCst);
        let _ = stream.shutdown(Shutdown::Both);
        self.set(false);
    }

    /// Wait until the reader is not held.
    fn pass(&self) {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.ended.wait_while(held, |held| *held));
    }
}

/// The lower tester's end of one stream link.
pub struct StreamLink {
    stream: Arc<TcpStream>,
    framing: Framing,
    clock: Arc<dyn Clock>,
    tapping: Option<Tapping>,
    /// How many writes were made.
    written: u64,
    cancel: Cancel,
    /// Ends a reader that has not begun.
    begin: Sender<bool>,
    hold: Arc<Hold>,
    reader: Option<JoinHandle<()>>,
    _shut_by_cancel: Wake,
}

/// The reading of a link made to be handed on ([`StreamLink::unread`]), which has not begun.
#[must_use = "the link reads nothing until its reading is begun"]
pub struct Unbegun(Sender<bool>);

impl Unbegun {
    /// Let the link read: what the implementation writes, and its end, are heard from here on.
    pub fn begin(self) {
        let _ = self.0.send(true);
    }
}

impl StreamLink {
    /// The link over the connected `stream`, whose arrivals go `to` who hears it, timed by
    /// `clock`, and whose reads and writes `tap` is told of. `cancel` shuts the link down.
    ///
    /// Nagle's algorithm is turned off, so each write leaves when it is made and the two writes of
    /// a split reach the implementation as two segments.
    pub fn over(
        stream: TcpStream,
        framing: Framing,
        clock: Arc<dyn Clock>,
        to: HeardBy,
        tap: Option<LinkTap>,
        cancel: &Cancel,
    ) -> io::Result<Self> {
        let (link, reading) = Self::unread(stream, framing, clock, to, tap, cancel)?;
        reading.begin();
        Ok(link)
    }

    /// [`Self::over`] for a link another thread is handed: nothing of it is heard until its reading
    /// is begun. What is heard of a link is answered on it at once, so a link whose reading began
    /// before it was handed on would be written to where it is not held yet.
    pub fn unread(
        stream: TcpStream,
        framing: Framing,
        clock: Arc<dyn Clock>,
        to: HeardBy,
        tap: Option<LinkTap>,
        cancel: &Cancel,
    ) -> io::Result<(Self, Unbegun)> {
        stream.set_nodelay(true)?;
        let tapping = tap
            .map(|tap| {
                let ends = (stream.local_addr()?, stream.peer_addr()?);
                Ok::<_, io::Error>(Tapping::on(tap, Carrier::Tcp, ends, &to))
            })
            .transpose()?;
        let stream = Arc::new(stream);
        let reading = Reading {
            stream: Arc::clone(&stream),
            clock: Arc::clone(&clock),
            tapping: tapping.clone(),
            last_read: Duration::ZERO,
            pieces: 0,
        };
        let hold = Arc::new(Hold::default());
        let shut = (Arc::clone(&stream), Arc::clone(&hold));
        let shut_by_cancel = cancel.on_cancel(move || {
            shut.1.end(&shut.0);
        });
        let (begin, begun) = mpsc::channel();
        let holding = Arc::clone(&hold);
        let reader = thread::spawn(move || {
            if begun.recv() == Ok(true) {
                read_messages(reading, framing, Handing::to(to), &holding);
            }
        });
        let unbegun = Unbegun(begin.clone());
        let link = StreamLink {
            stream,
            framing,
            clock,
            tapping,
            written: 0,
            cancel: cancel.clone(),
            begin,
            hold,
            reader: Some(reader),
            _shut_by_cancel: shut_by_cancel,
        };
        Ok((link, unbegun))
    }

    /// Hold the link's reading, or end the hold. A held link reads at most the message its reader
    /// waits for already; the rest, and the link's end, are heard once the hold ends.
    pub fn hold(&self, held: bool) {
        self.hold.set(held);
    }

    /// Write `message` as one write, or as the two writes of `split`: the counts of the writes it
    /// left as, among those a tap of the link is told of.
    ///
    /// A split whose first or second write would hold no octet sends nothing.
    pub fn write(
        &mut self,
        message: &[u8],
        split: Option<Split>,
    ) -> Result<RangeInclusive<u64>, WriteRefused> {
        let first = self.written;
        let framed = self.framed(message)?;
        let Some(split) = split else {
            self.write_part(&framed)?;
            return Ok(first..=first);
        };
        let at = usize::from(split.first_octets);
        if at == 0 {
            return Err(WriteRefused::FirstWriteEmpty);
        }
        if at >= framed.len() {
            return Err(WriteRefused::SecondWriteEmpty {
                first_octets: split.first_octets,
                octets: framed.len(),
            });
        }
        self.write_part(&framed[..at])?;
        // The socket is shut down on the thread that cancels, which may come after this one wakes.
        if self.cancel.wait(split.gap) {
            return Err(WriteRefused::Cancelled);
        }
        self.write_part(&framed[at..])?;
        Ok(first..=first + 1)
    }

    /// Write `messages`, in their order, as one write: the count of it, as [`Self::write`] gives it.
    pub fn write_joined(
        &mut self,
        messages: &[Vec<u8>],
    ) -> Result<RangeInclusive<u64>, WriteRefused> {
        let first = self.written;
        let mut joined = Vec::new();
        for message in messages {
            joined.extend_from_slice(&self.framed(message)?);
        }
        self.write_part(&joined)?;
        Ok(first..=first)
    }

    /// The count the next write has, among those a tap of the link is told of.
    pub(crate) fn next_write(&self) -> u64 {
        self.written
    }

    /// `message` as the link carries it, its length before it where the framing is this side's.
    fn framed<'m>(&self, message: &'m [u8]) -> Result<Cow<'m, [u8]>, WriteRefused> {
        match self.framing {
            Framing::Batch => Ok(Cow::Borrowed(message)),
            Framing::TmpFrame { max } => {
                let length = u32::try_from(message.len())
                    .ok()
                    .filter(|length| *length <= max)
                    .ok_or(WriteRefused::Overlong {
                        octets: message.len(),
                        max,
                    })?;
                let mut framed = length.to_be_bytes().to_vec();
                framed.extend_from_slice(message);
                Ok(Cow::Owned(framed))
            }
        }
    }

    /// One write of `octets`, which the tap is told of once it is made. Of one that ends early the
    /// tap is told what left: the implementation may read that much.
    fn write_part(&mut self, octets: &[u8]) -> Result<(), WriteRefused> {
        let at = self.clock.elapsed();
        let (left, ended) = write_whole(&*self.stream, octets);
        if left > 0 {
            self.written += 1;
            if let Some(tapping) = &self.tapping {
                tapping.hand(Direction::ToImplementation, at, &octets[..left]);
            }
        }
        ended.map_err(|error| {
            if self.cancel.is_cancelled() {
                WriteRefused::Cancelled
            } else {
                WriteRefused::Io(HostError::from(error))
            }
        })
    }
}

impl Drop for StreamLink {
    fn drop(&mut self) {
        // The reader is blocked in a read of the same socket, which shutting it down ends, is held,
        // or waits to begin, which it then never does.
        self.hold.end(&self.stream);
        let _ = self.begin.send(false);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Write `octets` to `stream`: how many it took, and why it did not take them all.
fn write_whole(mut stream: impl Write, octets: &[u8]) -> (usize, io::Result<()>) {
    let mut left = 0;
    while left < octets.len() {
        match stream.write(&octets[left..]) {
            Ok(0) => return (left, Err(io::ErrorKind::WriteZero.into())),
            Ok(taken) => left += taken,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return (left, Err(error)),
        }
    }
    (left, Ok(()))
}

/// One message read by its framing, or a TMP frame whose body is past the bound.
enum Framed {
    Message(Vec<u8>),
    Overlong(u32),
}

/// Read messages from `reading` and hand them on until the link ends, then report how. None is read
/// while `hold` holds.
fn read_messages(mut reading: Reading, framing: Framing, mut handing: Handing, hold: &Hold) {
    let last = loop {
        hold.pass();
        let first = reading.pieces;
        match read_message(&mut reading, framing) {
            Ok(Framed::Message(octets)) => {
                // A read asks for no octet past the message, and its length is at least one read.
                let pieces = first..=reading.pieces - 1;
                let message = LinkEvent::Message { octets, pieces };
                if !handing.hand(reading.last_read, message) {
                    return;
                }
            }
            Ok(Framed::Overlong(length)) => break LinkEvent::Overlong { length },
            Err(error) => {
                let how = closed_by(&error);
                if let (Some(tapping), false) = (&reading.tapping, hold.ours.load(Ordering::SeqCst))
                {
                    tapping.ended(reading.last_read, how);
                }
                break LinkEvent::Closed { how };
            }
        }
    };
    handing.hand(reading.last_read, last);
}

/// One message, as the run decodes it.
fn read_message(stream: &mut impl Read, framing: Framing) -> io::Result<Framed> {
    match framing {
        Framing::Batch => {
            let mut length = [0u8; 2];
            stream.read_exact(&mut length)?;
            let mut octets = vec![0u8; length.len() + usize::from(u16::from_le_bytes(length))];
            octets[..length.len()].copy_from_slice(&length);
            stream.read_exact(&mut octets[length.len()..])?;
            Ok(Framed::Message(octets))
        }
        Framing::TmpFrame { max } => {
            let mut length = [0u8; 4];
            stream.read_exact(&mut length)?;
            let length = u32::from_be_bytes(length);
            if length > max {
                return Ok(Framed::Overlong(length));
            }
            let mut octets = vec![0u8; length as usize];
            stream.read_exact(&mut octets)?;
            Ok(Framed::Message(octets))
        }
    }
}

/// How a read that failed with `error` ended the link.
fn closed_by(error: &io::Error) -> Closed {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        Closed::Eof
    } else {
        Closed::Reset
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::Mutex;

    use super::*;
    use crate::clock::WallClock;

    const WAIT: Duration = Duration::from_secs(10);
    const NOTHING_FOR: Duration = Duration::from_millis(100);
    const TMP: Framing = Framing::TmpFrame { max: 16 };

    /// A link of the lower tester framed by `framing`, its arrivals, and the implementation's
    /// end of it, over loopback.
    fn linked(framing: Framing) -> (StreamLink, Receiver<Heard>, TcpStream) {
        linked_tapped(framing, None)
    }

    /// [`linked`], with `tap` told of its octets.
    fn linked_tapped(
        framing: Framing,
        tap: Option<LinkTap>,
    ) -> (StreamLink, Receiver<Heard>, TcpStream) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
        let lower = TcpStream::connect(listener.local_addr().expect("the listener's address"))
            .expect("dial loopback");
        let (peer, _) = listener.accept().expect("accept");
        peer.set_read_timeout(Some(WAIT)).expect("read timeout");
        let (events, arrivals) = mpsc::channel();
        let clock = Arc::new(WallClock::starting_now());
        let cancel = Cancel::default();
        let link = StreamLink::over(lower, framing, clock, heard_by(events), tap, &cancel)
            .expect("the link");
        (link, arrivals, peer)
    }

    /// A link of the lower tester whose reading has not begun, that reading, its arrivals, and the
    /// implementation's end of it, over loopback.
    fn unread() -> (StreamLink, Unbegun, Receiver<Heard>, TcpStream) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
        let lower = TcpStream::connect(listener.local_addr().expect("the listener's address"))
            .expect("dial loopback");
        let (peer, _) = listener.accept().expect("accept");
        let (events, arrivals) = mpsc::channel();
        let clock = Arc::new(WallClock::starting_now());
        let cancel = Cancel::default();
        let (link, unbegun) = StreamLink::unread(
            lower,
            Framing::Batch,
            clock,
            heard_by(events),
            None,
            &cancel,
        )
        .expect("the link");
        (link, unbegun, arrivals, peer)
    }

    /// Who hears the link of key 3, all it hands on.
    fn heard_by(events: Sender<Heard>) -> HeardBy {
        HeardBy {
            key: 3,
            events,
            most: usize::MAX,
        }
    }

    /// A message of `octets`.
    fn message(octets: &[u8]) -> LinkEvent {
        LinkEvent::Message {
            octets: octets.to_vec(),
            pieces: 0..=0,
        }
    }

    /// What is heard of a link handed no more than `most`, on which `events` came, each at its
    /// second.
    fn heard_of(most: usize, events: &[LinkEvent]) -> Vec<(Duration, LinkEvent)> {
        let (hears, arrivals) = mpsc::channel();
        let mut handing = Handing::to(HeardBy {
            key: 3,
            events: hears,
            most,
        });
        for (at, event) in (0..).zip(events) {
            assert!(handing.hand(Duration::from_secs(at), event.clone()));
        }
        drop(handing);
        arrivals
            .iter()
            .map(|heard| match heard {
                Heard::Link(arrival) => (arrival.at, arrival.event),
                other => panic!("{other:?} is no arrival"),
            })
            .collect()
    }

    #[test]
    fn a_link_hands_on_its_most_then_says_so_and_nothing_after() {
        let most = 2 * BESIDE_ITS_OCTETS + 3;
        let came = [
            message(&[1, 2]),
            message(&[3]),
            message(&[]),
            message(&[4]),
            LinkEvent::Closed { how: Closed::Eof },
        ];
        let heard = [
            (Duration::ZERO, message(&[1, 2])),
            (Duration::from_secs(1), message(&[3])),
            (Duration::from_secs(2), LinkEvent::Overrun { most }),
        ];
        assert_eq!(heard_of(most, &came), heard);
    }

    #[test]
    fn a_link_that_handed_on_all_it_may_still_tells_its_end() {
        let came = [message(&[]), LinkEvent::Closed { how: Closed::Eof }];
        let heard = [
            (Duration::ZERO, came[0].clone()),
            (Duration::from_secs(1), came[1].clone()),
        ];
        assert_eq!(heard_of(BESIDE_ITS_OCTETS, &came), heard);
    }

    #[test]
    fn a_link_nobody_hears_says_so() {
        let (events, arrivals) = mpsc::channel();
        drop(arrivals);
        let end = LinkEvent::Closed { how: Closed::Eof };
        assert!(!Handing::to(heard_by(events)).hand(Duration::ZERO, end));
    }

    /// A tap that keeps what it is told.
    #[derive(Default)]
    struct Kept(Mutex<Vec<(TappedLink, Direction, Vec<u8>)>>);

    impl Tap for Kept {
        fn octets(
            &self,
            link: &TappedLink,
            direction: Direction,
            _at: Duration,
            octets: &[u8],
        ) -> io::Result<()> {
            self.0
                .lock()
                .unwrap()
                .push((link.clone(), direction, octets.to_vec()));
            Ok(())
        }
    }

    /// `body` with its length before it, as a batch.
    fn batch(body: &[u8]) -> Vec<u8> {
        let mut octets = u16::try_from(body.len())
            .expect("a body a length holds")
            .to_le_bytes()
            .to_vec();
        octets.extend_from_slice(body);
        octets
    }

    /// The next thing that arrived on the link, which must be the link of key 3.
    fn next_arrival(arrivals: &Receiver<Heard>) -> Arrival {
        match arrivals.recv_timeout(WAIT).expect("an arrival") {
            Heard::Link(arrival) => {
                assert_eq!(arrival.key, 3);
                arrival
            }
            other => panic!("{other:?} is no arrival"),
        }
    }

    /// What the next arrival is.
    fn next(arrivals: &Receiver<Heard>) -> LinkEvent {
        next_arrival(arrivals).event
    }

    /// The next message, and the counts of the reads it arrived in.
    fn next_message(arrivals: &Receiver<Heard>) -> (Vec<u8>, RangeInclusive<u64>) {
        match next(arrivals) {
            LinkEvent::Message { octets, pieces } => (octets, pieces),
            other => panic!("{other:?} is no message"),
        }
    }

    /// The peer has nothing more to read for a while.
    fn assert_nothing_to_read(peer: &mut TcpStream) {
        peer.set_read_timeout(Some(NOTHING_FOR))
            .expect("short timeout");
        let mut octet = [0u8; 1];
        let error = peer.read(&mut octet).expect_err("no octet");
        assert!(
            matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ),
            "{error}"
        );
        peer.set_read_timeout(Some(WAIT)).expect("read timeout");
    }

    #[test]
    fn a_split_write_reaches_the_peer_as_two_writes_cut_at_its_octet() {
        let (mut link, _arrivals, mut peer) = linked(Framing::Batch);
        let message = batch(&(0u8..20).collect::<Vec<_>>());
        let split = Split {
            first_octets: 7,
            gap: Duration::from_secs(1),
        };
        let sent = message.clone();
        let writer = thread::spawn(move || {
            let outcome = link.write(&sent, Some(split));
            (link, outcome)
        });

        let mut first = [0u8; 7];
        peer.read_exact(&mut first).expect("the first write");
        assert_eq!(first, message[..7]);
        assert_nothing_to_read(&mut peer);
        let mut rest = vec![0u8; message.len() - 7];
        peer.read_exact(&mut rest).expect("the second write");
        assert_eq!(rest, message[7..]);

        let (_link, outcome) = writer.join().expect("the writer");
        outcome.expect("the split write");
    }

    #[test]
    fn a_tap_is_told_of_each_write_and_of_every_octet_read() {
        let kept = Arc::new(Kept::default());
        let tap = LinkTap {
            tap: Arc::clone(&kept) as Arc<dyn Tap>,
            port: "link".to_string(),
            interface: Some("eth-test".to_string()),
        };
        let (mut link, arrivals, mut peer) = linked_tapped(Framing::Batch, Some(tap));
        let message = batch(&[1, 2, 3, 4, 5, 6]);
        let split = Split {
            first_octets: 3,
            gap: Duration::ZERO,
        };
        assert_eq!(link.write(&message, Some(split)), Ok(0..=1));
        assert_eq!(link.write(&message, None), Ok(2..=2));
        let mut written = vec![0u8; 2 * message.len()];
        peer.read_exact(&mut written).expect("the writes");
        let answers = [batch(&[9, 8]), batch(&[7])];
        let mut read = Vec::new();
        for answer in &answers {
            peer.write_all(answer).expect("a batch");
            let (octets, pieces) = next_message(&arrivals);
            assert_eq!(&octets, answer);
            read.push(pieces);
        }

        let kept = kept.0.lock().unwrap().clone();
        let lower = (
            peer.peer_addr().expect("the lower tester's end"),
            peer.local_addr().expect("the implementation's end"),
        );
        for (tapped, _, _) in &kept {
            assert_eq!(tapped.port, "link");
            assert_eq!(tapped.interface.as_deref(), Some("eth-test"));
            assert_eq!((tapped.local, tapped.peer), lower);
        }
        let to: Vec<&[u8]> = kept
            .iter()
            .filter(|(_, direction, _)| *direction == Direction::ToImplementation)
            .map(|(_, _, octets)| octets.as_slice())
            .collect();
        assert_eq!(to, [&message[..3], &message[3..], &message[..]]);
        let from: Vec<&[u8]> = kept
            .iter()
            .filter(|(_, direction, _)| *direction == Direction::FromImplementation)
            .map(|(_, _, octets)| octets.as_slice())
            .collect();
        // The counts of a message's reads name, among what the tap was told, its octets.
        for (pieces, answer) in read.iter().zip(&answers) {
            let (first, last) = (*pieces.start() as usize, *pieces.end() as usize);
            assert_eq!(from[first..=last].concat(), *answer);
        }
        assert_eq!(*read[1].end() as usize, from.len() - 1);
    }

    /// A clock that moves one microsecond each time it is read, so that two readings never agree.
    #[derive(Default)]
    struct Ticking(std::sync::atomic::AtomicU64);

    impl Clock for Ticking {
        fn elapsed(&self) -> Duration {
            let micros = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Duration::from_micros(micros + 1)
        }
    }

    #[test]
    fn an_arrival_is_timed_by_the_given_clock_at_the_tap_reading_of_its_last_piece() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
        let lower = TcpStream::connect(listener.local_addr().expect("the listener's address"))
            .expect("dial loopback");
        let (mut peer, _) = listener.accept().expect("accept");
        peer.set_read_timeout(Some(WAIT)).expect("read timeout");
        let timed = Arc::new(TimedKept::default());
        let tap = LinkTap {
            tap: Arc::clone(&timed) as Arc<dyn Tap>,
            port: "link".to_string(),
            interface: None,
        };
        let (events, arrivals) = mpsc::channel();
        let clock: Arc<dyn Clock> = Arc::new(Ticking::default());
        let cancel = Cancel::default();
        let mut link = StreamLink::over(
            lower,
            Framing::Batch,
            clock,
            heard_by(events),
            Some(tap),
            &cancel,
        )
        .expect("link");

        let message = batch(&[1, 2, 3]);
        peer.write_all(&message[..2]).expect("the length");
        peer.write_all(&message[2..]).expect("the body");
        let arrival = next_arrival(&arrivals);
        assert!(
            matches!(&arrival.event, LinkEvent::Message { octets, .. } if *octets == message),
            "{arrival:?}"
        );
        link.write(&batch(&[9]), None).expect("a write");

        let told = timed.0.lock().unwrap().clone();
        let last_read = told
            .iter()
            .filter(|(direction, _)| *direction == Direction::FromImplementation)
            .map(|(_, at)| *at)
            .next_back()
            .expect("a read was told");
        assert_eq!(arrival.at, last_read, "{told:?}");
        let written: Vec<Duration> = told
            .iter()
            .filter(|(direction, _)| *direction == Direction::ToImplementation)
            .map(|(_, at)| *at)
            .collect();
        assert_eq!(written.len(), 1, "{told:?}");
        assert!(
            written[0] > arrival.at,
            "the write reads the clock again: {told:?}"
        );
    }

    /// A tap that keeps the direction and the instant of each thing it is told.
    #[derive(Default)]
    struct TimedKept(Mutex<Vec<(Direction, Duration)>>);

    impl Tap for TimedKept {
        fn octets(
            &self,
            _link: &TappedLink,
            direction: Direction,
            at: Duration,
            _octets: &[u8],
        ) -> io::Result<()> {
            self.0.lock().unwrap().push((direction, at));
            Ok(())
        }
    }

    /// A writer that takes `takes` octets, then answers as `then` says.
    struct Takes {
        takes: usize,
        then: fn() -> io::Result<usize>,
        interrupted: bool,
    }

    impl Write for Takes {
        fn write(&mut self, octets: &[u8]) -> io::Result<usize> {
            if !std::mem::replace(&mut self.interrupted, true) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if self.takes == 0 {
                return (self.then)();
            }
            let taken = self.takes.min(octets.len()).min(2);
            self.takes -= taken;
            Ok(taken)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_write_that_ends_early_says_how_much_was_taken() {
        let wrote = |takes, then| {
            let taker = Takes {
                takes,
                then,
                interrupted: false,
            };
            let (left, ended) = write_whole(taker, &[1, 2, 3, 4, 5]);
            (left, ended.map_err(|error| error.kind()))
        };
        assert_eq!(wrote(5, || Ok(0)), (5, Ok(())));
        assert_eq!(
            wrote(3, || Ok(0)),
            (3, Err(io::ErrorKind::WriteZero)),
            "a socket that takes nothing"
        );
        assert_eq!(
            wrote(3, || Err(io::ErrorKind::BrokenPipe.into())),
            (3, Err(io::ErrorKind::BrokenPipe))
        );
    }

    #[test]
    fn a_write_the_split_refuses_is_told_to_no_tap() {
        let kept = Arc::new(Kept::default());
        let tap = LinkTap {
            tap: Arc::clone(&kept) as Arc<dyn Tap>,
            port: "link".to_string(),
            interface: None,
        };
        let (mut link, _arrivals, _peer) = linked_tapped(Framing::Batch, Some(tap));
        let split = Split {
            first_octets: 0,
            gap: Duration::ZERO,
        };
        assert!(link.write(&batch(&[1]), Some(split)).is_err());
        assert!(kept.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_split_outside_the_message_is_refused_and_sends_nothing() {
        let (mut link, _arrivals, mut peer) = linked(Framing::Batch);
        let message = batch(&[1, 2, 3]);
        for at in [0, 5, 6] {
            let split = Split {
                first_octets: at,
                gap: Duration::ZERO,
            };
            match link.write(&message, Some(split)) {
                Err(WriteRefused::FirstWriteEmpty) => assert_eq!(at, 0),
                Err(WriteRefused::SecondWriteEmpty {
                    first_octets,
                    octets,
                }) => {
                    assert_eq!((first_octets, octets), (at, 5));
                }
                other => panic!("a split at {at} was {other:?}"),
            }
        }
        assert_nothing_to_read(&mut peer);
    }

    #[test]
    fn the_link_hands_each_batch_whole_however_it_was_written() {
        let (_link, arrivals, mut peer) = linked(Framing::Batch);
        let one = batch(&[0xaa; 3]);
        let two = batch(&[0xbb; 4]);
        let three = batch(&[0xcc; 5]);
        let mut together = one.clone();
        together.extend_from_slice(&two);
        peer.write_all(&together).expect("two batches in one write");
        peer.write_all(&three[..4]).expect("a batch's start");
        thread::sleep(NOTHING_FOR);
        peer.write_all(&three[4..]).expect("its rest");

        for octets in [one, two, three] {
            assert_eq!(next_message(&arrivals).0, octets);
        }
        assert!(arrivals.try_recv().is_err(), "nothing more");
    }

    #[test]
    fn a_tmp_message_is_handed_without_its_length_and_written_with_it() {
        let (mut link, arrivals, mut peer) = linked(TMP);
        let mut frame = 3u32.to_be_bytes().to_vec();
        frame.extend_from_slice(&[0xa1, 0x00, 0x01]);
        peer.write_all(&frame).expect("a frame");
        assert_eq!(next_message(&arrivals).0, [0xa1, 0x00, 0x01]);

        link.write(&[0xa1, 0x00, 0x02], None).expect("a message");
        let mut written = [0u8; 7];
        peer.read_exact(&mut written).expect("its frame");
        assert_eq!(written, [0, 0, 0, 3, 0xa1, 0x00, 0x02]);

        match link.write(&[0; 17], None) {
            Err(WriteRefused::Overlong { octets, max }) => assert_eq!((octets, max), (17, 16)),
            other => panic!("a message past the bound was {other:?}"),
        }
        assert_nothing_to_read(&mut peer);
    }

    #[test]
    fn a_tmp_frame_past_the_bound_ends_the_reading() {
        let (_link, arrivals, mut peer) = linked(TMP);
        let mut frame = 17u32.to_be_bytes().to_vec();
        frame.extend_from_slice(&[0; 17]);
        peer.write_all(&frame).expect("an overlong frame");
        assert_eq!(next(&arrivals), LinkEvent::Overlong { length: 17 });
        assert!(
            arrivals.recv_timeout(NOTHING_FOR).is_err(),
            "nothing is read after it"
        );
    }

    /// What the implementation writes on a link made to be handed on is heard once its reading is
    /// begun, and a link let go of before that heard nothing and ends its reader. Turned red by a
    /// reader that reads as it is made, whose link let go of heard at least its end.
    #[test]
    fn a_link_made_unread_hears_nothing_until_its_reading_is_begun() {
        let message = batch(&[7; 10]);
        let (_link, unbegun, arrivals, mut peer) = unread();
        peer.write_all(&message).expect("a batch");
        unbegun.begin();
        match next(&arrivals) {
            LinkEvent::Message { octets, .. } => assert_eq!(octets, message),
            other => panic!("the batch was {other:?}"),
        }

        let (link, unbegun, arrivals, mut peer) = unread();
        peer.write_all(&message).expect("a batch");
        drop(link);
        unbegun.begin();
        let heard: Vec<Heard> = arrivals.iter().collect();
        assert_eq!(heard, [], "of a link whose reading never began");
    }

    #[test]
    fn a_peer_that_ends_the_stream_closes_the_link_by_eof() {
        let (_link, arrivals, peer) = linked(Framing::Batch);
        drop(peer);
        assert_eq!(next(&arrivals), LinkEvent::Closed { how: Closed::Eof });
    }

    #[test]
    fn a_peer_that_ends_the_stream_inside_a_batch_closes_by_eof_and_hands_nothing() {
        let (_link, arrivals, mut peer) = linked(Framing::Batch);
        let message = batch(&[7; 10]);
        peer.write_all(&message[..5]).expect("part of a batch");
        drop(peer);
        assert_eq!(next(&arrivals), LinkEvent::Closed { how: Closed::Eof });
    }

    #[test]
    fn a_peer_that_resets_the_connection_closes_the_link_by_reset() {
        let (_link, arrivals, peer) = linked(Framing::Batch);
        socket2::SockRef::from(&peer)
            .set_linger(Some(Duration::ZERO))
            .expect("linger of zero");
        drop(peer);
        assert_eq!(next(&arrivals), LinkEvent::Closed { how: Closed::Reset });
    }
}
