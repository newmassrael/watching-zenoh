// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lower tester's end of a stream test link (TCP).
//!
//! A batch on a link that does not keep message boundaries is its length in two octets,
//! little-endian, then the batch (B-BATCH-1; the codec document `stream_batch`). The link hands
//! the run each batch whole, length included, as the octets the run decodes with that codec, and
//! writes each message the run sends as one write, or as the two writes a `split-next-write` of
//! the adapter control port asked for. A thread reads the link, so a batch or the link's close is
//! seen at the instant it arrives and not when the run next asks.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The octets of the length before each batch.
pub const LENGTH_OCTETS: usize = 2;

/// How the implementation ended the link (`link-closed`, `how`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// A read found the end of the stream, between two batches or inside one.
    Eof,
    /// The stack ended the connection abnormally: a reset, or any other error a read gave.
    Reset,
}

/// What the link saw, at the instant since the link's epoch it saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// One batch, its length octets included.
    Message {
        /// When its last octet was read.
        at: Duration,
        /// The length and the batch.
        octets: Vec<u8>,
    },
    /// The implementation ended the link; nothing follows it.
    Closed {
        /// When the read that ended found it.
        at: Duration,
        /// How.
        how: Closed,
    },
}

/// A `split-next-write`: the next message leaves as two writes, the first of its first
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
#[derive(Debug)]
pub enum WriteRefused {
    /// The split asked for a first write of no octet.
    FirstWriteEmpty,
    /// The split asked for a second write of no octet: the message ends within its first.
    SecondWriteEmpty {
        /// The split's first write.
        first_octets: u16,
        /// The message's octet count.
        octets: usize,
    },
    /// The link was reported closed before the write.
    Closed,
    /// The socket refused the write.
    Io(io::Error),
}

/// The lower tester's end of one stream link.
pub struct StreamLink {
    stream: TcpStream,
    events: Receiver<LinkEvent>,
    split: Option<Split>,
    closed: bool,
    reader: Option<JoinHandle<()>>,
}

impl StreamLink {
    /// The link over the connected `stream`, whose events are timed from `epoch`.
    ///
    /// Nagle's algorithm is turned off, so each write leaves when it is made and the two writes of
    /// a split reach the implementation as two segments.
    pub fn over(stream: TcpStream, epoch: Instant) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        let reading = stream.try_clone()?;
        let (sender, events) = mpsc::channel();
        let reader = thread::spawn(move || read_batches(reading, epoch, &sender));
        Ok(StreamLink {
            stream,
            events,
            split: None,
            closed: false,
            reader: Some(reader),
        })
    }

    /// Write the next message as `split` says. A later split replaces one not yet used.
    pub fn split_next_write(&mut self, split: Split) {
        self.split = Some(split);
    }

    /// Write `octets`, one message, as one write or as the split held for it.
    ///
    /// The split is used by this write whatever its outcome; one whose octet is not inside the
    /// message sends nothing.
    pub fn write(&mut self, octets: &[u8]) -> Result<(), WriteRefused> {
        let split = self.split.take();
        if self.closed {
            return Err(WriteRefused::Closed);
        }
        let Some(split) = split else {
            return self.stream.write_all(octets).map_err(WriteRefused::Io);
        };
        let at = usize::from(split.first_octets);
        if at == 0 {
            return Err(WriteRefused::FirstWriteEmpty);
        }
        if at >= octets.len() {
            return Err(WriteRefused::SecondWriteEmpty {
                first_octets: split.first_octets,
                octets: octets.len(),
            });
        }
        self.stream
            .write_all(&octets[..at])
            .map_err(WriteRefused::Io)?;
        thread::sleep(split.gap);
        self.stream
            .write_all(&octets[at..])
            .map_err(WriteRefused::Io)
    }

    /// The next event already seen, if any.
    pub fn try_event(&mut self) -> Option<LinkEvent> {
        match self.events.try_recv() {
            Ok(event) => Some(self.taken(event)),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => None,
        }
    }

    /// The next event, waiting at most `timeout` for it.
    pub fn wait_event(&mut self, timeout: Duration) -> Option<LinkEvent> {
        match self.events.recv_timeout(timeout) {
            Ok(event) => Some(self.taken(event)),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Once the run has been told the link closed, a write is refused and a held split dropped.
    fn taken(&mut self, event: LinkEvent) -> LinkEvent {
        if matches!(event, LinkEvent::Closed { .. }) {
            self.closed = true;
            self.split = None;
        }
        event
    }
}

impl Drop for StreamLink {
    fn drop(&mut self) {
        // The reader is blocked in a read of the same socket: shutting it down ends that read.
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Read batches from `stream` into `events` until the link ends, then report how.
fn read_batches(mut stream: TcpStream, epoch: Instant, events: &Sender<LinkEvent>) {
    let how = loop {
        match read_batch(&mut stream) {
            Ok(octets) => {
                let at = epoch.elapsed();
                if events.send(LinkEvent::Message { at, octets }).is_err() {
                    return;
                }
            }
            Err(error) => break closed_by(&error),
        }
    };
    let _ = events.send(LinkEvent::Closed {
        at: epoch.elapsed(),
        how,
    });
}

/// One batch, its length octets included.
fn read_batch(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0u8; LENGTH_OCTETS];
    stream.read_exact(&mut length)?;
    let mut octets = vec![0u8; LENGTH_OCTETS + usize::from(u16::from_le_bytes(length))];
    octets[..LENGTH_OCTETS].copy_from_slice(&length);
    stream.read_exact(&mut octets[LENGTH_OCTETS..])?;
    Ok(octets)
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

    use super::*;

    const WAIT: Duration = Duration::from_secs(10);
    const NOTHING_FOR: Duration = Duration::from_millis(100);

    /// A link of the lower tester and the implementation's end of it, over loopback.
    fn linked() -> (StreamLink, TcpStream) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
        let lower = TcpStream::connect(listener.local_addr().expect("the listener's address"))
            .expect("dial loopback");
        let (peer, _) = listener.accept().expect("accept");
        peer.set_read_timeout(Some(WAIT)).expect("read timeout");
        let link = StreamLink::over(lower, Instant::now()).expect("the link");
        (link, peer)
    }

    /// `body` with its length before it.
    fn batch(body: &[u8]) -> Vec<u8> {
        let mut octets = u16::try_from(body.len())
            .expect("a body a length holds")
            .to_le_bytes()
            .to_vec();
        octets.extend_from_slice(body);
        octets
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
        let (mut link, mut peer) = linked();
        let message = batch(&(0u8..20).collect::<Vec<_>>());
        link.split_next_write(Split {
            first_octets: 7,
            gap: Duration::from_secs(1),
        });
        let sent = message.clone();
        let writer = thread::spawn(move || {
            let outcome = link.write(&sent);
            (link, outcome)
        });

        let mut first = [0u8; 7];
        peer.read_exact(&mut first).expect("the first write");
        assert_eq!(first, message[..7]);
        assert_nothing_to_read(&mut peer);
        let mut rest = vec![0u8; message.len() - 7];
        peer.read_exact(&mut rest).expect("the second write");
        assert_eq!(rest, message[7..]);

        let (link, outcome) = writer.join().expect("the writer");
        outcome.expect("the split write");
        assert_eq!(link.split, None, "a split is used once");
    }

    #[test]
    fn a_split_outside_the_message_is_refused_and_sends_nothing() {
        let (mut link, mut peer) = linked();
        let message = batch(&[1, 2, 3]);
        for at in [0, 5, 6] {
            link.split_next_write(Split {
                first_octets: at,
                gap: Duration::ZERO,
            });
            match link.write(&message) {
                Err(WriteRefused::FirstWriteEmpty) => assert_eq!(at, 0),
                Err(WriteRefused::SecondWriteEmpty {
                    first_octets,
                    octets,
                }) => {
                    assert_eq!((first_octets, octets), (at, 5));
                }
                other => panic!("a split at {at} was {other:?}"),
            }
            assert_eq!(link.split, None, "a refused split is spent");
        }
        assert_nothing_to_read(&mut peer);
    }

    #[test]
    fn the_link_hands_each_batch_whole_however_it_was_written() {
        let (mut link, mut peer) = linked();
        let one = batch(&[0xaa; 3]);
        let two = batch(&[0xbb; 4]);
        let three = batch(&[0xcc; 5]);
        let mut together = one.clone();
        together.extend_from_slice(&two);
        peer.write_all(&together).expect("two batches in one write");
        peer.write_all(&three[..4]).expect("a batch's start");
        thread::sleep(NOTHING_FOR);
        peer.write_all(&three[4..]).expect("its rest");

        for expected in [one, two, three] {
            match link.wait_event(WAIT) {
                Some(LinkEvent::Message { octets, .. }) => assert_eq!(octets, expected),
                other => panic!("expected a batch, got {other:?}"),
            }
        }
        assert_eq!(link.try_event(), None);
    }

    #[test]
    fn a_peer_that_ends_the_stream_closes_the_link_by_eof() {
        let (mut link, peer) = linked();
        link.split_next_write(Split {
            first_octets: 1,
            gap: Duration::ZERO,
        });
        drop(peer);
        match link.wait_event(WAIT) {
            Some(LinkEvent::Closed { how, .. }) => assert_eq!(how, Closed::Eof),
            other => panic!("expected the close, got {other:?}"),
        }
        assert_eq!(link.split, None, "a split held at the close is dropped");
        assert!(matches!(
            link.write(&batch(&[1])),
            Err(WriteRefused::Closed)
        ));
    }

    #[test]
    fn a_peer_that_ends_the_stream_inside_a_batch_closes_by_eof_and_hands_nothing() {
        let (mut link, mut peer) = linked();
        let message = batch(&[7; 10]);
        peer.write_all(&message[..5]).expect("part of a batch");
        drop(peer);
        match link.wait_event(WAIT) {
            Some(LinkEvent::Closed { how, .. }) => assert_eq!(how, Closed::Eof),
            other => panic!("expected the close and no batch, got {other:?}"),
        }
    }

    #[test]
    fn a_peer_that_resets_the_connection_closes_the_link_by_reset() {
        let (mut link, peer) = linked();
        socket2::SockRef::from(&peer)
            .set_linger(Some(Duration::ZERO))
            .expect("linger of zero");
        drop(peer);
        match link.wait_event(WAIT) {
            Some(LinkEvent::Closed { how, .. }) => assert_eq!(how, Closed::Reset),
            other => panic!("expected the reset, got {other:?}"),
        }
        assert!(matches!(
            link.write(&batch(&[1])),
            Err(WriteRefused::Closed)
        ));
    }
}
