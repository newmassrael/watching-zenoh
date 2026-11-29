// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes between a session and the stream it is carried on: two rings of ciphertext, one the
//! session seals records into and one it opens them from. The session's [`Transport`] is the
//! pair, so no call into the library reaches the stream: a full ring is a want-write and an empty
//! one a want-read, states the call returns with, never waits. What moves bytes between the rings
//! and the stream is the stream's own code (`stream::TlsStream`), outside every session call.
//!
//! The rings' bytes are not the stream's: they lie where its dial took them (a cell of a table the
//! image declares, or the heap), and the wire holds where they are. A stream is made, moved into a
//! session's slot and moved again on the way, and each move is a copy on the stack the node runs
//! on, so rings held inside it would make each such frame two kilobytes larger.

use core::cell::{Cell, RefCell};
#[cfg(feature = "alloc")]
use core::ptr::NonNull;

use wz_session_core::byte_cells::ByteBuf;

use crate::channel::{Io, Transport};

/// The bytes of each ring the heap gives a stream. A full record of this crate's configuration
/// (`MBEDTLS_SSL_OUT_CONTENT_LEN` 1500 and its TLS 1.3 header, inner type and tag) crosses the
/// out-ring in two fills, and the stream below is written in turns of at most this. Seven bytes
/// in this crate's own tests, so that every session call there meets a full or an empty ring.
#[cfg(not(test))]
pub(crate) const RING_BYTES: usize = 1024;
#[cfg(test)]
pub(crate) const RING_BYTES: usize = 7;

/// Where a stream's two rings lie, held for as long as the stream is.
pub(crate) enum RingBytes {
    /// A buffer of the program's heap, as the box that made it handed it over.
    #[cfg(feature = "alloc")]
    Heap(NonNull<[u8]>),
    /// A cell of a table the image declares.
    Lent(ByteBuf),
}

impl RingBytes {
    /// Two rings of [`RING_BYTES`] each, from the heap.
    #[cfg(feature = "alloc")]
    pub(crate) fn heap() -> Self {
        let bytes = alloc::vec![0u8; 2 * RING_BYTES].into_boxed_slice();
        Self::Heap(NonNull::from(alloc::boxed::Box::leak(bytes)))
    }

    /// The first byte and how many there are, valid for as long as this is held.
    fn raw(&self) -> (*mut u8, usize) {
        match self {
            #[cfg(feature = "alloc")]
            Self::Heap(bytes) => (bytes.as_ptr().cast::<u8>(), bytes.len()),
            Self::Lent(buf) => buf.raw(),
        }
    }
}

#[cfg(feature = "alloc")]
impl Drop for RingBytes {
    fn drop(&mut self) {
        if let Self::Heap(bytes) = *self {
            // SAFETY: the pointer is the one `heap` took from its box, given back once, here.
            drop(unsafe { alloc::boxed::Box::from_raw(bytes.as_ptr()) });
        }
    }
}

/// A ring over `len` bytes at `base`, oldest first.
struct Ring {
    base: *mut u8,
    len: usize,
    /// Where the oldest byte lies.
    head: usize,
    /// How many bytes it holds.
    held: usize,
}

impl Ring {
    /// An empty ring over the `len` bytes at `base`, which no other ring and no borrow reaches
    /// for as long as the ring is used (`Wire::over` keeps them so). `len` is not zero.
    fn over(base: *mut u8, len: usize) -> Self {
        Self {
            base,
            len,
            head: 0,
            held: 0,
        }
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the ring's own bytes (`Ring::over`), and `&self` lends only shared borrows.
        unsafe { core::slice::from_raw_parts(self.base, self.len) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: the ring's own bytes (`Ring::over`), and `&mut self` makes this their only
        // borrow.
        unsafe { core::slice::from_raw_parts_mut(self.base, self.len) }
    }

    /// How many more bytes it takes.
    fn room(&self) -> usize {
        self.len - self.held
    }

    /// Put as much of `from` behind what it holds as it has room for: how many bytes.
    fn push(&mut self, from: &[u8]) -> usize {
        let n = from.len().min(self.room());
        let len = self.len;
        let tail = (self.head + self.held) % len;
        let first = n.min(len - tail);
        let bytes = self.bytes_mut();
        bytes[tail..tail + first].copy_from_slice(&from[..first]);
        bytes[..n - first].copy_from_slice(&from[first..n]);
        self.held += n;
        n
    }

    /// Copy the oldest bytes into `into`, as many as fit, and keep them: how many.
    fn peek(&self, into: &mut [u8]) -> usize {
        let n = into.len().min(self.held);
        let first = n.min(self.len - self.head);
        let bytes = self.bytes();
        into[..first].copy_from_slice(&bytes[self.head..self.head + first]);
        into[first..n].copy_from_slice(&bytes[..n - first]);
        n
    }

    /// Let go of the oldest `n` bytes (all it holds, when it holds fewer).
    fn consume(&mut self, n: usize) {
        let n = n.min(self.held);
        self.head = (self.head + n) % self.len;
        self.held -= n;
    }
}

/// The two rings of one session, and whether the stream ended behind what the in-ring holds.
///
/// The session reaches them through [`Transport`], which takes `&self`, inside a session call;
/// the stream reaches them through the `&mut` methods between calls. Both are made under the
/// session's lock (`stream::SessionCell`), so the cells are never borrowed twice; a borrow that
/// were refused would be a failed transport, not a panic.
pub(crate) struct Wire {
    /// Ciphertext the stream below delivered and the session has not opened.
    inbound: RefCell<Ring>,
    /// Ciphertext the session sealed and the stream below has not taken.
    outbound: RefCell<Ring>,
    /// The stream below ended behind what `inbound` holds.
    ended: Cell<bool>,
    /// The rings' bytes, the first half the in-ring's and the second the out-ring's: held for
    /// their drop, after the rings that point into them.
    _bytes: RingBytes,
}

impl Wire {
    /// The rings of a stream over `bytes`, half of them each; `None` when a half would hold
    /// nothing.
    pub(crate) fn over(bytes: RingBytes) -> Option<Self> {
        let (base, len) = bytes.raw();
        let half = len / 2;
        if half == 0 {
            return None;
        }
        // SAFETY: `half` is within the `len` bytes at `base`, and the two halves meet only at
        // that point, so neither ring reaches the other's bytes.
        let upper = unsafe { base.add(half) };
        Some(Self {
            inbound: RefCell::new(Ring::over(base, half)),
            outbound: RefCell::new(Ring::over(upper, half)),
            ended: Cell::new(false),
            _bytes: bytes,
        })
    }

    /// Copy the oldest sealed bytes into `into`, keeping them until [`Self::consume_out`] says
    /// how many the stream took: how many were copied, 0 when nothing is sealed.
    pub(crate) fn peek_out(&mut self, into: &mut [u8]) -> usize {
        self.outbound.get_mut().peek(into)
    }

    /// The stream took the oldest `n` sealed bytes.
    pub(crate) fn consume_out(&mut self, n: usize) {
        self.outbound.get_mut().consume(n);
    }

    /// How many bytes of the stream the in-ring has room for: none once the stream ended.
    pub(crate) fn in_room(&mut self) -> usize {
        if self.ended.get() {
            0
        } else {
            self.inbound.get_mut().room()
        }
    }

    /// Put bytes the stream delivered behind what the in-ring holds: how many it had room for.
    pub(crate) fn push_in(&mut self, bytes: &[u8]) -> usize {
        self.inbound.get_mut().push(bytes)
    }

    /// The stream ended: once the in-ring is empty the session reads the end.
    pub(crate) fn end_in(&mut self) {
        self.ended.set(true);
    }

    /// Whether the in-ring holds bytes the session has not opened.
    pub(crate) fn in_held(&mut self) -> bool {
        self.inbound.get_mut().held > 0
    }
}

impl Transport for Wire {
    fn send(&self, buf: &[u8]) -> Io {
        let Ok(mut outbound) = self.outbound.try_borrow_mut() else {
            return Io::Failed;
        };
        match outbound.push(buf) {
            0 => Io::WouldBlock,
            n => Io::Done(n),
        }
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        let Ok(mut inbound) = self.inbound.try_borrow_mut() else {
            return Io::Failed;
        };
        let n = inbound.peek(buf);
        inbound.consume(n);
        match n {
            0 if self.ended.get() => Io::Done(0),
            0 => Io::WouldBlock,
            n => Io::Done(n),
        }
    }
}

/// A wire over a cell of a table of its own, two rings of [`RING_BYTES`]: what a test stands a
/// session or a stream on.
#[cfg(test)]
pub(crate) fn test_wire() -> Wire {
    use wz_session_core::byte_cells::{ByteCells, ByteSource};
    let table: &'static ByteCells<{ 2 * RING_BYTES }, 1> =
        std::boxed::Box::leak(std::boxed::Box::new(ByteCells::new()));
    Wire::over(RingBytes::Lent(table.claim().expect("the cell is free"))).expect("two rings")
}

#[cfg(test)]
mod ring {
    use super::*;
    use std::boxed::Box;
    use wz_session_core::byte_cells::{ByteCells, ByteSource};

    /// A ring hands its bytes back in the order they went in across its end, takes no more than
    /// its room, and keeps what a peek copied until it is let go of. Turned red by a push or a
    /// peek that ignores the wrap (the second copy of each), or by a push past the room.
    #[test]
    fn a_ring_keeps_order_across_its_end_and_takes_only_its_room() {
        let mut bytes = [0u8; RING_BYTES];
        let mut ring = Ring::over(bytes.as_mut_ptr(), RING_BYTES);
        assert_eq!(ring.push(b"abcde"), 5);
        let mut out = [0u8; RING_BYTES];
        assert_eq!(ring.peek(&mut out[..3]), 3);
        assert_eq!(&out[..3], b"abc", "a peek copies the oldest");
        assert_eq!(ring.peek(&mut out[..3]), 3);
        assert_eq!(&out[..3], b"abc", "and keeps them until consumed");
        ring.consume(3);
        assert_eq!(
            ring.push(b"fghijkl"),
            RING_BYTES - 2,
            "only the room is taken"
        );
        assert_eq!(ring.room(), 0);
        let n = ring.peek(&mut out);
        assert_eq!(
            &out[..n],
            b"defghij",
            "the bytes across the end come back in order"
        );
        ring.consume(n);
        assert_eq!(ring.room(), RING_BYTES);
        assert_eq!(ring.peek(&mut out), 0, "nothing is left");
    }

    /// The session's transport over the rings: a full out-ring and an empty in-ring are want-write
    /// and want-read, never a wait, and an empty in-ring behind the end of the stream is the end.
    /// Turned red by a transport that answers an empty in-ring with the end before the stream
    /// ended, or a full out-ring with a count.
    #[test]
    fn the_rings_answer_a_full_or_empty_side_as_a_state_and_the_end_as_the_end() {
        let mut wire = test_wire();
        let mut buf = [0u8; 4];
        assert_eq!(wire.recv(&mut buf), Io::WouldBlock, "nothing came yet");
        assert_eq!(wire.push_in(b"hi"), 2);
        assert_eq!(wire.recv(&mut buf), Io::Done(2));
        assert_eq!(&buf[..2], b"hi");
        wire.end_in();
        assert_eq!(wire.in_room(), 0, "nothing is read past the end");
        assert_eq!(
            wire.recv(&mut buf),
            Io::Done(0),
            "the end, once the ring is empty"
        );

        assert_eq!(wire.send(b"0123456789"), Io::Done(RING_BYTES));
        assert_eq!(
            wire.send(b"x"),
            Io::WouldBlock,
            "a full out-ring is a want-write"
        );
        let mut out = [0u8; RING_BYTES];
        assert_eq!(wire.peek_out(&mut out), RING_BYTES);
        wire.consume_out(2);
        assert_eq!(wire.send(b"xyz"), Io::Done(2), "the room the stream made");
    }

    /// A wire's two rings are the two halves of the cell it was made over, each its own, and the
    /// cell goes back to its table when the wire is dropped. Turned red by rings that overlap (the
    /// out-ring's bytes read back where the in-ring's were put), or by a wire that does not hold
    /// its cell (`_bytes`).
    #[test]
    fn a_wire_takes_its_rings_from_the_two_halves_of_its_cell_and_gives_the_cell_back() {
        let table: &'static ByteCells<{ 2 * RING_BYTES }, 1> =
            Box::leak(Box::new(ByteCells::new()));
        let mut wire = Wire::over(RingBytes::Lent(table.claim().expect("the cell is free")))
            .expect("two rings");
        assert!(table.claim().is_none(), "the wire holds the one cell");
        assert_eq!(
            wire.send(b"0123456789"),
            Io::Done(RING_BYTES),
            "the out-ring is half the cell"
        );
        assert_eq!(wire.in_room(), RING_BYTES, "the in-ring is the other half");
        assert_eq!(wire.push_in(b"abcdefghij"), RING_BYTES);
        let mut sealed = [0u8; RING_BYTES];
        assert_eq!(wire.peek_out(&mut sealed), RING_BYTES);
        assert_eq!(
            &sealed, b"0123456",
            "what the in-ring took is not in the out-ring"
        );
        let mut opened = [0u8; RING_BYTES];
        assert_eq!(wire.recv(&mut opened), Io::Done(RING_BYTES));
        assert_eq!(
            &opened, b"abcdefg",
            "what the out-ring took is not in the in-ring"
        );
        drop(wire);
        assert_eq!(table.in_use(), 0, "the cell went back with the wire");
    }

    /// A cell whose halves would hold nothing makes no wire, and goes back; a cell of two bytes
    /// makes two rings of one. Turned red by a wire made over an empty half (whose ring divides by
    /// its length) or by a refusal of the smallest cell that holds two rings.
    #[test]
    fn a_cell_too_small_for_two_rings_makes_no_wire() {
        let one: &'static ByteCells<1, 1> = Box::leak(Box::new(ByteCells::new()));
        assert!(Wire::over(RingBytes::Lent(one.claim().expect("the cell is free"))).is_none());
        assert_eq!(one.in_use(), 0, "the refused cell went back");
        let two: &'static ByteCells<2, 1> = Box::leak(Box::new(ByteCells::new()));
        let wire = Wire::over(RingBytes::Lent(two.claim().expect("the cell is free")))
            .expect("two rings of one byte");
        assert_eq!(wire.send(b"xy"), Io::Done(1), "a ring of one byte");
    }

    /// The heap form's wire holds two rings of [`RING_BYTES`]. Turned red by a heap buffer of
    /// another length than two rings.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_wire_from_the_heap_holds_two_rings_of_the_heap_size() {
        let mut wire = Wire::over(RingBytes::heap()).expect("two rings");
        assert_eq!(wire.send(&[1u8; 3 * RING_BYTES]), Io::Done(RING_BYTES));
        assert_eq!(wire.in_room(), RING_BYTES);
    }
}

/// Two sessions whose rings are carried to each other by the stream's own moves (`peek_out`,
/// `push_in`, `consume_out`) and by nothing else: no stream, no socket, no wait.
#[cfg(all(test, feature = "vendored"))]
mod back_to_back {
    use super::*;
    use crate::channel::{Identity, Role, Session, Step, Want};
    use std::boxed::Box;
    use std::vec::Vec;

    /// Move what `from` sealed into `to`'s in-ring, as far as it has room: how many bytes.
    fn carry(from: &mut Wire, to: &mut Wire) -> usize {
        let mut chunk = [0u8; RING_BYTES];
        let room = to.in_room();
        let n = from.peek_out(&mut chunk[..room]);
        let n = to.push_in(&chunk[..n]);
        from.consume_out(n);
        n
    }

    fn identity(subject: &core::ffi::CStr) -> &'static Identity {
        Box::leak(Box::new(Identity::generate(subject).expect("an identity")))
    }

    /// One end's write of `payload` as Mbed TLS asks to be driven: a write that wanted the
    /// stream is made again with the same bytes and length until it completes.
    struct Writer<'a> {
        payload: &'a [u8],
        taken: usize,
        again: Option<usize>,
    }

    impl Writer<'_> {
        fn step(&mut self, session: &mut Session<'static, Wire>, wire: &Wire) {
            let rest = &self.payload[self.taken..];
            if rest.is_empty() {
                return;
            }
            let offer = &rest[..self.again.unwrap_or(rest.len())];
            match session.write(wire, offer).expect("a write") {
                Step::Done(n) => {
                    self.taken += n;
                    self.again = None;
                }
                Step::Wait(_) => self.again = Some(offer.len()),
            }
        }
    }

    /// The handshake is carried whole by moves between the two ends' rings of seven bytes, so
    /// both ends meet want-read and want-write on the way; then both ends write more than every
    /// ring holds at once, each write made again with the same bytes whenever it wanted the
    /// stream, and each end reads every byte the other wrote, once and in order. CONTROL: both
    /// wants were met. Turned red by a write made again with other bytes or another length
    /// (`ssl_write_real` counts the repeat's length as written), or by a transport that waits.
    #[test]
    fn two_sessions_carried_ring_to_ring_open_and_both_write_more_than_the_rings_hold() {
        let _library = crate::tests::library();
        let (client_id, server_id) = (identity(c"CN=wz-client"), identity(c"CN=wz-server"));
        let mut client: Session<'static, Wire> =
            Session::open(Role::Client, client_id).expect("a client session");
        let mut server: Session<'static, Wire> =
            Session::open(Role::Server, server_id).expect("a server session");
        let (mut client_wire, mut server_wire) = (test_wire(), test_wire());

        let (mut wanted_read, mut wanted_write) = (false, false);
        let (mut client_done, mut server_done) = (false, false);
        for _ in 0..100_000 {
            for (session, wire, done) in [
                (&mut client, &client_wire, &mut client_done),
                (&mut server, &server_wire, &mut server_done),
            ] {
                if !*done {
                    match session.handshake(wire).expect("a handshake step") {
                        Step::Done(()) => *done = true,
                        Step::Wait(Want::Read) => wanted_read = true,
                        Step::Wait(Want::Write) => wanted_write = true,
                    }
                }
            }
            let moved = carry(&mut client_wire, &mut server_wire)
                + carry(&mut server_wire, &mut client_wire);
            if client_done && server_done && moved == 0 {
                break;
            }
        }
        assert!(client_done && server_done, "the handshake did not finish");
        assert!(
            wanted_read && wanted_write,
            "CONTROL: the rings were small enough to be met full and empty"
        );

        let to_server: Vec<u8> = (0..5_000u32).map(|i| (i % 251) as u8).collect();
        let to_client: Vec<u8> = (0..5_000u32).map(|i| (i * 7 % 253) as u8).collect();
        let mut client_writer = Writer {
            payload: &to_server,
            taken: 0,
            again: None,
        };
        let mut server_writer = Writer {
            payload: &to_client,
            taken: 0,
            again: None,
        };
        let (mut at_server, mut at_client) = (Vec::new(), Vec::new());
        let mut buf = [0u8; 64];
        for _ in 0..1_000_000 {
            client_writer.step(&mut client, &client_wire);
            server_writer.step(&mut server, &server_wire);
            carry(&mut client_wire, &mut server_wire);
            carry(&mut server_wire, &mut client_wire);
            for (session, wire, got) in [
                (&mut client, &client_wire, &mut at_client),
                (&mut server, &server_wire, &mut at_server),
            ] {
                if let Step::Done(n) = session.read(wire, &mut buf).expect("a read") {
                    got.extend_from_slice(&buf[..n]);
                }
            }
            if at_server.len() >= to_server.len() && at_client.len() >= to_client.len() {
                break;
            }
        }
        assert_eq!(
            client_writer.taken,
            to_server.len(),
            "the client wrote it all"
        );
        assert_eq!(
            server_writer.taken,
            to_client.len(),
            "the server wrote it all"
        );
        assert!(
            at_server == to_server,
            "the server read every byte once, in order"
        );
        assert!(
            at_client == to_client,
            "the client read every byte once, in order"
        );
    }
}
