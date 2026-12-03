// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes between a session and the stream it is carried on: two rings of ciphertext, one the
//! session seals records into and one it opens them from. The session's [`Transport`] is the
//! pair, so no call into the library reaches the stream: a full ring is a want-write and an empty
//! one a want-read, states the call returns with, never waits. What moves bytes between the rings
//! and the stream is the stream's own code (`stream::TlsStream`), outside every session call.
//!
//! The rings' bytes and their state are not the stream's: they lie where its dial took them (a cell
//! of a table the image declares, or the heap), and the wire holds where they are. A stream is
//! made, moved into a session's slot and moved again on the way, and each move is a copy on the
//! stack the node runs on, so what the stream held inside it would be copied at each of them.

use core::mem::ManuallyDrop;
#[cfg(feature = "alloc")]
use core::ptr::NonNull;

use wz_session_core::byte_cells::{ByteBuf, ByteSource};

use crate::channel::{Io, Transport};

/// The bytes of each ring the heap gives a stream. A full record of this crate's configuration
/// (`MBEDTLS_SSL_OUT_CONTENT_LEN` 1500 and its TLS 1.3 header, inner type and tag) crosses the
/// out-ring in two fills, and the stream below is written in turns of at most this. Seven bytes
/// in this crate's own tests, so that every session call there meets a full or an empty ring.
#[cfg(not(test))]
pub(crate) const RING_BYTES: usize = 1024;
#[cfg(test)]
pub(crate) const RING_BYTES: usize = 7;

/// What a stream keeps beside its rings' bytes, at the front of the memory its dial took for it:
/// where each ring stands, whether the stream below ended, and where the write its session is
/// sealing stands. Kept there and not in the stream, as the bytes are, so that a stream that moves
/// copies none of it.
struct WireState {
    /// Where the in-ring's oldest byte lies.
    in_head: usize,
    /// How many bytes the in-ring holds.
    in_held: usize,
    /// Where the out-ring's oldest byte lies.
    out_head: usize,
    /// How many bytes the out-ring holds.
    out_held: usize,
    /// The stream below ended behind what the in-ring holds.
    ended: bool,
    /// The plaintext bytes of the last write the session finished, whose record may still lie in
    /// the out-ring: taken by the stream once the out-ring has drained onto the stream below.
    sealed: usize,
    /// The length of a write the session asked to be made again, 0 for none (a write offers at
    /// least one byte). Mbed TLS keeps the record it began from those bytes and takes it up only
    /// from a call with the same bytes and length: a repeat sends what is left of that record and
    /// counts the repeat's own length as written (`vendor/mbedtls/library/ssl_msg.c` @
    /// `we expect the high-level write function`).
    again: usize,
}

/// The bytes the state takes at the front of a cell, the padding to its alignment included: the
/// rings start this far in, wherever the cell lies.
pub(crate) const STATE_BYTES: usize =
    core::mem::size_of::<WireState>() + core::mem::align_of::<WireState>() - 1;

/// The bytes of a cell that holds a stream's state and two rings of [`RING_BYTES`].
pub(crate) const CELL_BYTES: usize = STATE_BYTES + 2 * RING_BYTES;

/// Where a stream's state and rings lie, held for as long as the stream is.
pub(crate) enum RingBytes {
    /// A buffer of the program's heap, as the box that made it handed it over.
    #[cfg(feature = "alloc")]
    Heap(NonNull<[u8]>),
    /// A cell of a table the image declares, claimed by [`Self::lent`] and given back by the drop.
    Lent(ManuallyDrop<ByteBuf>),
}

// SAFETY: the bytes are this value's alone, wherever it is dropped. A heap buffer goes back to
// the program's allocator, which takes a buffer back on any thread. A table's cell is claimed
// (`RingBytes::lent`) and given back (the drop) under the library's lock, which a build with
// `host-lock` has, so its flag is written by one thread at a time, each write ordered after the
// last by the lock, whichever thread the stream ends on.
#[cfg(feature = "host-lock")]
unsafe impl Send for RingBytes {}

impl RingBytes {
    /// A cell of [`CELL_BYTES`], from the heap.
    #[cfg(feature = "alloc")]
    pub(crate) fn heap() -> Self {
        let bytes = alloc::vec![0u8; CELL_BYTES].into_boxed_slice();
        Self::Heap(NonNull::from(alloc::boxed::Box::leak(bytes)))
    }

    /// A cell of `table`, claimed under the library's lock, which the drop gives it back under:
    /// `None` when every cell is out.
    pub(crate) fn lent(table: &'static (dyn ByteSource + Sync)) -> Option<Self> {
        crate::lock::locked(|| table.claim()).map(|buf| Self::Lent(ManuallyDrop::new(buf)))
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

impl Drop for RingBytes {
    fn drop(&mut self) {
        match self {
            #[cfg(feature = "alloc")]
            Self::Heap(bytes) => {
                // SAFETY: the pointer is the one `heap` took from its box, given back once, here.
                drop(unsafe { alloc::boxed::Box::from_raw(bytes.as_ptr()) });
            }
            Self::Lent(buf) => crate::lock::locked(|| {
                // SAFETY: the claim is dropped once, here, and nothing reads it after.
                unsafe { ManuallyDrop::drop(buf) }
            }),
        }
    }
}

/// One ring over `bytes`, oldest first, standing where `head` and `held` say.
struct Ring<'a> {
    bytes: &'a mut [u8],
    /// Where the oldest byte lies.
    head: &'a mut usize,
    /// How many bytes it holds.
    held: &'a mut usize,
}

impl Ring<'_> {
    /// How many more bytes it takes.
    fn room(&self) -> usize {
        self.bytes.len() - *self.held
    }

    /// Put as much of `from` behind what it holds as it has room for: how many bytes.
    fn push(&mut self, from: &[u8]) -> usize {
        let len = self.bytes.len();
        let n = from.len().min(self.room());
        let tail = (*self.head + *self.held) % len;
        let first = n.min(len - tail);
        self.bytes[tail..tail + first].copy_from_slice(&from[..first]);
        self.bytes[..n - first].copy_from_slice(&from[first..n]);
        *self.held += n;
        n
    }

    /// Copy the oldest bytes into `into`, as many as fit, and keep them: how many.
    fn peek(&self, into: &mut [u8]) -> usize {
        let head = *self.head;
        let n = into.len().min(*self.held);
        let first = n.min(self.bytes.len() - head);
        into[..first].copy_from_slice(&self.bytes[head..head + first]);
        into[first..n].copy_from_slice(&self.bytes[..n - first]);
        n
    }

    /// Let go of the oldest `n` bytes (all it holds, when it holds fewer).
    fn consume(&mut self, n: usize) {
        let n = n.min(*self.held);
        *self.head = (*self.head + n) % self.bytes.len();
        *self.held -= n;
    }
}

/// The parts of a wire's cell, each its own: the two rings with their places, and the rest of
/// the state.
struct Parts<'a> {
    inbound: Ring<'a>,
    outbound: Ring<'a>,
    ended: &'a mut bool,
    sealed: &'a mut usize,
    again: &'a mut usize,
}

/// The two rings of one session, whether the stream ended behind what the in-ring holds, and the
/// write the session is sealing, all in the one cell the wire holds (`WireState` at its front,
/// then the in-ring, then the out-ring).
///
/// The session reaches the rings through [`Transport`], which takes `&self`, inside a session
/// call; the stream reaches them through the `&mut` methods between calls. Both are made under
/// the session's lock (`stream::SessionCell`), which lends the wire to one call at a time, and
/// no call keeps a part of the cell past its return, so no two borrows of a part are ever live.
pub(crate) struct Wire {
    bytes: RingBytes,
}

impl Wire {
    /// The state and the rings of a stream over `bytes`: the state at their front, then half of
    /// the rest for each ring; `None` when a ring would hold nothing.
    pub(crate) fn over(bytes: RingBytes) -> Option<Self> {
        let (_, len) = bytes.raw();
        if len.checked_sub(STATE_BYTES)? / 2 == 0 {
            return None;
        }
        let wire = Self { bytes };
        // SAFETY: the state's place lies in the cell (`Self::state`), aligned for it, and nothing
        // else reaches the cell, which is this wire's alone from here on.
        unsafe {
            wire.state().write(WireState {
                in_head: 0,
                in_held: 0,
                out_head: 0,
                out_held: 0,
                ended: false,
                sealed: 0,
                again: 0,
            });
        }
        Some(wire)
    }

    /// Where the state lies: the first address in the cell aligned for it, which is less than its
    /// alignment in, so the state ends within [`STATE_BYTES`].
    fn state(&self) -> *mut WireState {
        let (base, _) = self.bytes.raw();
        // A byte address can always be aligned at run time, so the offset is below the alignment.
        base.wrapping_add(base.align_offset(core::mem::align_of::<WireState>()))
            .cast::<WireState>()
    }

    /// The parts of the cell.
    ///
    /// # Safety
    /// No other part of this wire's cell is borrowed while these are, which the session's lock
    /// and the methods below, each of which lets its parts go before it returns, see to.
    unsafe fn parts(&self) -> Parts<'_> {
        let (base, len) = self.bytes.raw();
        let half = (len - STATE_BYTES) / 2;
        let state = self.state();
        // SAFETY: the state lies within the cell's first `STATE_BYTES` (`Self::state`), written by
        // `Self::over`; the rings follow, `half` bytes each and within `len` (`Self::over` found
        // room for them), so no two parts share a byte; the caller's contract makes these the only
        // borrows of them.
        unsafe {
            let rings = base.add(STATE_BYTES);
            Parts {
                inbound: Ring {
                    bytes: core::slice::from_raw_parts_mut(rings, half),
                    head: &mut (*state).in_head,
                    held: &mut (*state).in_held,
                },
                outbound: Ring {
                    bytes: core::slice::from_raw_parts_mut(rings.add(half), half),
                    head: &mut (*state).out_head,
                    held: &mut (*state).out_held,
                },
                ended: &mut (*state).ended,
                sealed: &mut (*state).sealed,
                again: &mut (*state).again,
            }
        }
    }

    /// [`Self::parts`], for a caller that holds the wire alone.
    fn parts_mut(&mut self) -> Parts<'_> {
        // SAFETY: `&mut self` is the only way to the wire, and so to its cell, while these live.
        unsafe { self.parts() }
    }

    /// Copy the oldest sealed bytes into `into`, keeping them until [`Self::consume_out`] says
    /// how many the stream took: how many were copied, 0 when nothing is sealed.
    pub(crate) fn peek_out(&mut self, into: &mut [u8]) -> usize {
        self.parts_mut().outbound.peek(into)
    }

    /// The stream took the oldest `n` sealed bytes.
    pub(crate) fn consume_out(&mut self, n: usize) {
        self.parts_mut().outbound.consume(n);
    }

    /// How many bytes of the stream the in-ring has room for: none once the stream ended.
    pub(crate) fn in_room(&mut self) -> usize {
        let parts = self.parts_mut();
        if *parts.ended {
            0
        } else {
            parts.inbound.room()
        }
    }

    /// Put bytes the stream delivered behind what the in-ring holds: how many it had room for.
    pub(crate) fn push_in(&mut self, bytes: &[u8]) -> usize {
        self.parts_mut().inbound.push(bytes)
    }

    /// The stream ended: once the in-ring is empty the session reads the end.
    pub(crate) fn end_in(&mut self) {
        *self.parts_mut().ended = true;
    }

    /// Whether the in-ring holds bytes the session has not opened.
    pub(crate) fn in_held(&mut self) -> bool {
        *self.parts_mut().inbound.held > 0
    }

    /// The plaintext bytes of the last write the session finished, taken: 0 until another
    /// finishes.
    pub(crate) fn take_sealed(&mut self) -> usize {
        core::mem::take(self.parts_mut().sealed)
    }

    /// The length of the write the session asked to be made again, if it asked.
    pub(crate) fn again(&mut self) -> Option<usize> {
        let again = *self.parts_mut().again;
        (again > 0).then_some(again)
    }

    /// The session finished a write of `n` plaintext bytes: nothing is to be made again.
    pub(crate) fn finished(&mut self, n: usize) {
        let parts = self.parts_mut();
        *parts.again = 0;
        *parts.sealed = n;
    }

    /// The session asked for the write of `len` bytes, at least one, to be made again.
    pub(crate) fn make_again(&mut self, len: usize) {
        *self.parts_mut().again = len;
    }
}

impl Transport for Wire {
    fn send(&self, buf: &[u8]) -> Io {
        // SAFETY: a session call holds the wire under the session's lock, and these parts are let
        // go before the call returns to the library.
        let mut parts = unsafe { self.parts() };
        match parts.outbound.push(buf) {
            0 => Io::WouldBlock,
            n => Io::Done(n),
        }
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        // SAFETY: as `send`.
        let mut parts = unsafe { self.parts() };
        let n = parts.inbound.peek(buf);
        parts.inbound.consume(n);
        match n {
            0 if *parts.ended => Io::Done(0),
            0 => Io::WouldBlock,
            n => Io::Done(n),
        }
    }
}

/// A wire over a cell of a table of its own, two rings of [`RING_BYTES`]: what a test stands a
/// session or a stream on.
#[cfg(test)]
pub(crate) fn test_wire() -> Wire {
    use wz_session_core::byte_cells::ByteCells;
    let table: &'static ByteCells<CELL_BYTES, 1> =
        std::boxed::Box::leak(std::boxed::Box::new(ByteCells::new()));
    Wire::over(RingBytes::lent(table).expect("the cell is free")).expect("two rings")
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
        let (mut bytes, mut head, mut held) = ([0u8; RING_BYTES], 0, 0);
        let mut ring = Ring {
            bytes: &mut bytes,
            head: &mut head,
            held: &mut held,
        };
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

    /// A wire's two rings are the two halves of its cell past the state, each its own, and the
    /// cell goes back to its table when the wire is dropped. Turned red by rings that overlap (the
    /// out-ring's bytes read back where the in-ring's were put, `rings.add(half)` in
    /// `Wire::parts`), or by a wire that does not hold its cell.
    #[test]
    fn a_wire_takes_its_rings_from_the_two_halves_of_its_cell_and_gives_the_cell_back() {
        let table: &'static ByteCells<CELL_BYTES, 1> = Box::leak(Box::new(ByteCells::new()));
        let mut wire =
            Wire::over(RingBytes::lent(table).expect("the cell is free")).expect("two rings");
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

    /// A cell with no room past the state for two rings of a byte makes no wire, and goes back;
    /// one with room for exactly that makes two rings of one. Turned red by a wire made over an
    /// empty ring (whose place divides by its length), by rings laid over the state, or by a
    /// refusal of the smallest cell that holds both.
    #[test]
    fn a_cell_too_small_for_its_state_and_two_rings_makes_no_wire() {
        let short: &'static ByteCells<{ STATE_BYTES + 1 }, 1> =
            Box::leak(Box::new(ByteCells::new()));
        assert!(Wire::over(RingBytes::lent(short).expect("the cell is free")).is_none());
        assert_eq!(short.in_use(), 0, "the refused cell went back");
        let least: &'static ByteCells<{ STATE_BYTES + 2 }, 1> =
            Box::leak(Box::new(ByteCells::new()));
        let mut wire = Wire::over(RingBytes::lent(least).expect("the cell is free"))
            .expect("two rings of one byte");
        assert_eq!(wire.send(b"xy"), Io::Done(1), "a ring of one byte");
        assert_eq!(wire.push_in(b"z"), 1);
        let mut one = [0u8; 1];
        assert_eq!(wire.peek_out(&mut one), 1);
        assert_eq!(
            &one, b"x",
            "the out-ring kept its byte beside the in-ring's"
        );
    }

    /// The write a session is sealing is kept with the rings: what it finished is taken once, and
    /// a write it asked to be made again is named until one finishes. Turned red by a take that
    /// leaves the count (`core::mem::take` in `Wire::take_sealed`), or a finish that keeps the
    /// write to make again (`*parts.again = 0` in `Wire::finished`).
    #[test]
    fn a_wire_keeps_the_write_its_session_is_sealing() {
        let mut wire = test_wire();
        assert_eq!(wire.again(), None, "a new wire has no write to make again");
        assert_eq!(wire.take_sealed(), 0);
        wire.make_again(5);
        assert_eq!(wire.again(), Some(5));
        wire.finished(5);
        assert_eq!(wire.again(), None, "the write was made");
        assert_eq!(wire.take_sealed(), 5);
        assert_eq!(wire.take_sealed(), 0, "taken once");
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
