// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link read ahead by a send that waits for its room where nothing else reads what the peer sends
//! meanwhile: a build of one thread, and a send made in a callback of the thread that reads the
//! link. What the wait reads stays in the link's buffer, behind what it holds, for the link's next
//! receive, and is looked through for the peer's Close and no further, as the callbacks the rest may
//! run are the program's, which is inside its own send. So is what it reads while the session holds a
//! unit of the buffer, the one the callback was handed: it lies behind that unit, and moves nothing.
//!
//! A reader's wait may last as long as its peer takes to read, and more may come meanwhile than the
//! buffer holds, or a datagram, of which it holds one. That goes to the store the wait lends
//! ([`InputStore`]), and the link reads its socket no more until it took all of it back
//! ([`StreamFlow::take_back`]), so nothing the peer sent later is handed over first.
//!
//! The wait may be the link's own ([`super::in_call`], or [`super::rest`] for a session of one link)
//! or the session's over its links (`SessionDatagramLink::read_ahead`). Input is waited for beside
//! room while the buffer has room for it. A peer that sent more than that is waited on for room
//! alone in the session's wait, which its reset ends, as closing a stream it has not read to its
//! end resets it.

use wz_session_core::wire_const::T_MID_CLOSE;

#[cfg(feature = "keeps-rest")]
use crate::session_drive::{InputStore, ReadBy};

use super::*;

/// What a send that read its link ahead found ([`StreamFlow::look_ahead`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ahead {
    /// The read added input to what the link holds.
    Added,
    /// The stream held nothing the link could add, so its input is worth a wait.
    Quiet,
    /// The link reads none now, so its input would end a wait at once and stay where it is.
    Shut,
}

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// Whether the thread that sends is the one that reads the link, so a send that waits reads it
    /// ahead: where the link's cells are one thread's.
    pub(super) const READS_AHEAD: bool =
        !<C::Count as wz_session_core::byte_cells::CountCell>::ATOMIC;

    /// Look for the peer's Close among the whole batches the link holds, for a send that waits for
    /// its stream's room, what the stream holds read behind them first where `reads`: what the
    /// read found, or the failure of a link whose peer left. None is read where the buffer is full,
    /// the pool has none, or the link reads through or in places of the stream's own. A Close behind another message of its batch,
    /// or in a batch written compressed or framed for a serial line, is the next receive's to find.
    // Cold and apart: a send reaches it only to wait.
    #[cold]
    #[inline(never)]
    pub(super) fn look_ahead(&self, reads: bool) -> Result<Ahead, SocketFault> {
        let socket = self.stream_socket();
        // A read the stream completes into the buffer takes the input the wait is to end on, so
        // such a stream is read before the wait too.
        let posts = socket.completes_into_buffer();
        let reads = reads || posts;
        // What the store keeps of the link goes before what its socket holds.
        #[cfg(feature = "keeps-rest")]
        if self.rx.aside.get() {
            return Ok(Ahead::Shut);
        }
        if self.reads_in_place() || (!reads && self.rx.spent.get() == self.rx.held.get()) {
            return Ok(Ahead::Shut);
        }
        #[cfg(feature = "handshake-sieve")]
        if self.reading_through() {
            return Ok(Ahead::Shut);
        }
        #[cfg(feature = "ws")]
        if self.framing().opening() {
            return Ok(Ahead::Shut);
        }
        if self.rx.out.get() {
            return self.look_behind_unit(reads);
        }
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            return Ok(Ahead::Shut);
        };
        let Reading { buf, right } = &mut *reading;
        let Some((bytes, holders)) = buf.bytes_watched() else {
            return Ok(Ahead::Shut);
        };
        let pooled = holders.is_some();
        // A payload may keep the bytes below what was read, which a move to the front would write.
        let shared = holders.is_some_and(|count| count.get(Ordering::Acquire) > 1);
        // One posted is ended here, or found done, in the room the receive that posted it left it,
        // which nothing moved since.
        if posts {
            socket.wait_readable_by(right.lend(), 0);
            if matches!(socket.posted_read(), PostedRead::Pending) {
                return Ok(Ahead::Shut);
            }
        }
        let mut start = self.rx.spent.get();
        let mut held = self.rx.held.get();
        if start > 0 && held == bytes.len() && !shared {
            if let Some(whole) = bytes.get_mut(..held).filter(|_| start < held) {
                whole.copy_within(start.., 0);
            }
            held = held.saturating_sub(start);
            start = 0;
            // Told at once: a read that ends the link leaves what was moved for the next receive.
            self.rx.spent.set(start);
            self.rx.held.set(held);
        }
        let room = bytes.get_mut(held..).unwrap_or_default();
        let asked = room.len();
        let read = match asked {
            0 => None,
            _ if reads => self.read_ended(right.lend(), room)?,
            _ => None,
        };
        if read == Some(0) {
            return Err(SocketFault::PEER_LEFT);
        }
        let more = match read {
            Some(got) => got == asked,
            None => self.rx.behind.get().more(),
        };
        held = held.saturating_add(read.unwrap_or(0));
        self.rx.spent.set(start);
        self.rx.held.set(held);
        let first = self.front_of(bytes, start, held, false);
        self.rx.behind.set(Behind::after(Some(first), more));
        self.look_for_leaving(bytes, start, held, first)?;
        // As the receive leaves it: a pool's buffer that holds nothing of the link's goes back.
        if pooled && start == held {
            self.rx.spent.set(0);
            self.rx.held.set(0);
            buf.idle();
        }
        Ok(match read {
            Some(_) => Ahead::Added,
            None if asked == 0 => Ahead::Shut,
            None => Ahead::Quiet,
        })
    }

    /// [`Self::look_ahead`] of a link whose session holds a unit of the buffer, which a callback may
    /// read yet: what is read lies behind all the buffer holds, and no byte before it is moved or
    /// written. The session done with the unit, the front behind it is read anew (`Self::unit_over`).
    fn look_behind_unit(&self, reads: bool) -> Result<Ahead, SocketFault> {
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            return Ok(Ahead::Shut);
        };
        let Reading { buf, right } = &mut *reading;
        let (start, mut held) = (self.rx.spent.get(), self.rx.held.get());
        let Some(room) = buf.behind(held) else {
            return Ok(Ahead::Shut);
        };
        let asked = room.len();
        let read = match asked {
            0 => None,
            _ if reads => self.stream_socket().try_read_by(right.lend(), room)?,
            _ => None,
        };
        if let Some(got) = read {
            if got == 0 {
                return Err(SocketFault::PEER_LEFT);
            }
            held = held.saturating_add(got);
            self.rx.held.set(held);
            self.rx.behind.set(match got == asked {
                true => Behind::PartMore,
                false => Behind::Part,
            });
        }
        // Where a framing does not say so at its unit's head, a Close behind it is the next
        // receive's to find.
        let ends = buf
            .held_from(start)
            .and_then(|unit| self.unit_ends(unit))
            .map(|used| start.saturating_add(used));
        if let Some(ends) = ends {
            if let Some(behind) = buf.behind(ends) {
                let held = held.saturating_sub(ends);
                let first = self.front_of(behind, 0, held, false);
                self.look_for_leaving(behind, 0, held, first)?;
            }
        }
        Ok(match read {
            Some(_) => Ahead::Added,
            None if asked == 0 => Ahead::Shut,
            None => Ahead::Quiet,
        })
    }

    /// Where the unit at the front of `unit` ends, as its head says it, of a framing whose head is
    /// the length of the batch behind it.
    fn unit_ends(&self, unit: &[u8]) -> Option<usize> {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            let prefix = unit.first_chunk::<LEAN_LENGTH_BYTES>()?;
            return Some(lean_length(*prefix).saturating_add(LEAN_LENGTH_BYTES));
        }
        let prefix = unit.first_chunk::<STREAM_BATCH_LENGTH_BYTES>()?;
        let length = usize::from(u16::from_le_bytes(*prefix));
        self.framing()
            .length_prefixed()
            .then_some(length.saturating_add(STREAM_BATCH_LENGTH_BYTES))
    }

    /// Look through the whole batches of `bytes[at..held]`, the first of them `unit`, for the peer's
    /// leaving: its Close leading a batch, or its end inside the framing.
    fn look_for_leaving(
        &self,
        bytes: &mut [u8],
        mut at: usize,
        held: usize,
        mut unit: Front,
    ) -> Result<(), SocketFault> {
        loop {
            at = match unit {
                Front::Skip(used) if used > 0 => at.saturating_add(used),
                Front::Batch {
                    at: body,
                    len,
                    used,
                } if used > 0 => {
                    let header = self
                        .framing()
                        .header(bytes.get(at..).unwrap_or_default(), body)
                        .filter(|_| len > 0);
                    if header.is_some_and(|header| header & 0x1F == T_MID_CLOSE) {
                        return Err(SocketFault::PEER_LEFT);
                    }
                    at.saturating_add(used)
                }
                Front::Closed => return Err(SocketFault::PEER_LEFT),
                _ => return Ok(()),
            };
            unit = self.front_of(bytes, at, held, false);
        }
    }

    /// [`Self::look_ahead`] of all the stream holds that the buffer has room for, for a wait made
    /// with nothing of the link held (`SessionDatagramLink::read_ahead`): whether the wait is to end
    /// on input too, or `None` for a link whose peer left, which writes nothing more, as one whose
    /// stream failed a write. A reader's store takes what the buffer has no room for, and every
    /// datagram: a link holds one, which its next step reads.
    #[cfg(feature = "keeps-rest")]
    pub(crate) fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        let store = match by {
            ReadBy::Reader(store) => Some(store),
            ReadBy::Sender => None,
        };
        let datagram = self.datagram().is_some();
        if store.is_none() && (!Self::READS_AHEAD || datagram) {
            return Some(false);
        }
        if self.unwritable() {
            return None;
        }
        if !datagram {
            loop {
                match self.look_ahead(true) {
                    Ok(Ahead::Added) => {}
                    Ok(Ahead::Quiet) => return Some(true),
                    Ok(Ahead::Shut) => break,
                    Err(fault) => {
                        self.fail(&self.tx.hold(), fault);
                        return None;
                    }
                }
            }
        }
        match store {
            None => Some(false),
            // As the look with a store before this one left it.
            Some(None) => Some(self.rx.quiet.get()),
            Some(Some(store)) => match self.read_aside(store) {
                Ok(quiet) => {
                    self.rx.quiet.set(quiet);
                    Some(quiet)
                }
                Err(fault) => {
                    self.fail(&self.tx.hold(), fault);
                    None
                }
            },
        }
    }

    /// Read what the link's socket holds into `store`, behind what it keeps of the link, until the
    /// socket holds no more, which it answers, or the store has no room for more. Nothing is read of a
    /// link whose input lies in places of its stack's, or whose framing has units of its own beside
    /// the batches: those are answered as they are read, by the link's receive.
    #[cfg(feature = "keeps-rest")]
    fn read_aside(&self, store: &dyn InputStore) -> Result<bool, SocketFault> {
        let datagram = self.datagram();
        let (lends, posts) = match datagram {
            Some(_) => {
                let socket = self.datagram_socket();
                (socket.lends_in_place(), socket.completes_into_buffer())
            }
            None => {
                let socket = self.stream_socket();
                (self.reads_in_place(), socket.completes_into_buffer())
            }
        };
        if lends || !(datagram.is_some() || self.framing().length_prefixed()) {
            return Ok(false);
        }
        #[cfg(feature = "handshake-sieve")]
        if self.reading_through() {
            return Ok(false);
        }
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            return Ok(false);
        };
        let Reading { buf, right } = &mut *reading;
        // Into a buffer of the link's own a read may be posted, which takes what comes next.
        if posts && !buf.is_pooled() {
            return Ok(false);
        }
        let most = self.rx.len();
        let least = if datagram.is_some() { most } else { 1 };
        loop {
            let mut read = Ok(None);
            let kept = store.keep(least, datagram.is_some(), &mut |room| {
                read = match datagram {
                    Some(peer) => {
                        let len = room.len().min(most);
                        let room = room.get_mut(..len).unwrap_or_default();
                        self.next_admitted(peer, right.lend(), room, true)
                    }
                    None => self.stream_socket().try_read_by(right.lend(), room),
                };
                match read {
                    Ok(Some(got)) => got,
                    _ => 0,
                }
            });
            match read {
                _ if !kept => return Ok(false),
                Ok(Some(0)) => return Err(SocketFault::PEER_LEFT),
                Ok(Some(_)) => {
                    self.rx.aside.set(true);
                    // What the socket holds is not the next receive's to read.
                    self.rx.behind.set(match self.rx.behind.get() {
                        Behind::PartMore => Behind::Part,
                        Behind::WholeMore => Behind::Whole,
                        behind => behind,
                    });
                }
                Ok(None) => return Ok(true),
                // The next receive meets one that ends the link again, behind what came before it.
                Err(_) if datagram.is_some() => return Ok(false),
                Err(fault) => return Err(fault),
            }
        }
    }

    /// Take what `store` keeps of the link back into its buffer, behind what that holds, for the step
    /// that reads the link next: whether the step may read it, which it may not where the buffer had
    /// no room now. While the store keeps more a whole unit lies at the front, so a step that takes one
    /// reads none of its socket.
    #[cfg(feature = "keeps-rest")]
    pub(crate) fn take_back(&self, store: &dyn InputStore) -> bool {
        if self.rx.out.get() {
            return false;
        }
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            return false;
        };
        let buf = &mut reading.buf;
        let datagram = self.datagram().is_some();
        let (start, mut held) = (self.rx.spent.get(), self.rx.held.get());
        if datagram && start < held {
            return true;
        }
        let Some((mut bytes, holders)) = buf.bytes_watched() else {
            return false;
        };
        let pooled = holders.is_some();
        if start > 0 {
            // As the receive moves the part of a batch before it reads for the rest.
            if holders.is_some_and(|count| count.get(Ordering::Acquire) > 1) {
                bytes = match buf.leave(start, held) {
                    Some((view, _)) => view,
                    None => return false,
                };
            } else if let Some(whole) = bytes.get_mut(..held) {
                whole.copy_within(start.., 0);
            }
            held = held.saturating_sub(start);
        }
        let mut more = true;
        while more && !(datagram && held > 0) {
            let room = bytes.get_mut(held..).unwrap_or_default();
            if room.is_empty() {
                break;
            }
            let (gave, left) = store.give(room);
            held = held.saturating_add(gave);
            more = left;
        }
        self.rx.aside.set(more);
        self.rx.spent.set(0);
        self.rx.held.set(held);
        // Once all is back the stream may hold what came behind it; a datagram's socket says so itself.
        let first = self.front_of(bytes, 0, held, false);
        self.rx
            .behind
            .set(Behind::after(Some(first), !(datagram || more)));
        if pooled && held == 0 {
            buf.idle();
        }
        true
    }
}
