// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A slot a link lent for one outbound frame, as a [`TxBuf`].
//!
//! ARCHITECTURE section 9.1: the codec writes directly into a pool slot and the
//! link sends that slot. [`BoxedLinkDriver::tx_lend`] is the link
//! lending the slot; [`TxLease`] is the session holding it. The lease's frame
//! ([`TxLease::frame_mut`]) is a [`TxBuf`] over the slot's memory after the
//! headroom the link reserved, so every outbound encoder that writes to a
//! `TxBuf` writes into the link's own slot with no change, and
//! [`TxLease::send`] gives the slot back to the link by ownership. A lease that is dropped unsent returns the slot through
//! [`BoxedLinkDriver::tx_slot_abort`], so no path out of the encoder leaks one.
//!
//! The lease holds a raw pointer, which makes it neither `Send` nor `Sync`:
//! it lives for one synchronous encode-and-send under the conduit's lock and
//! is never stored. A frame that stays open across calls (the session's batch,
//! filled one message per call) is put down as an [`OpenSlot`] by a holder that
//! keeps it under a lock of its own and knows from a record of its own that the
//! slot is still lent: it keeps the frame's write state, takes the next message
//! where the frame lies ([`OpenSlot::frame_mut`]), and is picked up again with
//! [`TxLease::pick_up`] to be sent, without a question to the driver.
//!
//! The targets are spelled out in full: this page's text is merged with the
//! outer doc on `pub mod tx_lease;` and the merged text resolves its relative
//! links from the crate root, so a bare name would not be found.
//!
//! [`TxBuf`]: crate::tx_buf::TxBuf
//! [`TxLease`]: crate::tx_lease::TxLease
//! [`TxLease::send`]: crate::tx_lease::TxLease::send
//! [`TxLease::frame_mut`]: crate::tx_lease::TxLease::frame_mut
//! [`OpenSlot::frame_mut`]: crate::tx_lease::OpenSlot::frame_mut
//! [`OpenSlot`]: crate::tx_lease::OpenSlot
//! [`TxLease::pick_up`]: crate::tx_lease::TxLease::pick_up
//! [`BoxedLinkDriver::tx_lend`]: crate::link::BoxedLinkDriver::tx_lend
//! [`BoxedLinkDriver::tx_slot_abort`]: crate::link::BoxedLinkDriver::tx_slot_abort

use core::ptr;
use core::slice;

use sce_forge_runtime::codec::CodecError;

use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxLent, TxSlot, TxSlotGrant};
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::tx_buf::TxBuf;

/// The write state of a frame in a lent slot: where the slot's memory is, where writes stop, the
/// link's headroom and the bytes written after it. The one [`TxBuf`] of a lent frame, which the
/// lease holds while the frame is written ([`TxLease`]) and the holder of an open frame between
/// two calls ([`OpenSlot`]): a message that joins the open frame is written through it where the
/// holder keeps it, and putting a frame down or picking it up moves it whole.
///
/// It does not know whether the slot is still lent: each of its two holders does, the lease by
/// being alive and the open slot by its holder's record, and lends it out only then. It is
/// private to this module, so no cursor exists apart from a holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameCursor {
    /// First byte of the slot (the headroom's first byte).
    base: *mut u8,
    /// Where writes stop: the slot's whole length, headroom included, or less once the frame is
    /// held to a budget ([`Self::hold_to`]).
    total: usize,
    /// Bytes at the front that belong to the link's framing.
    headroom: usize,
    /// Frame bytes written after the headroom.
    len: usize,
}

impl FrameCursor {
    /// How many frame bytes the slot can hold after its headroom.
    fn capacity(&self) -> usize {
        // The headroom is never past the slot: a lent slot's lies in it (`TxLent`).
        self.total.wrapping_sub(self.headroom)
    }

    /// See [`TxLease::hold_to`].
    fn hold_to(&mut self, end: usize) {
        let end = self.headroom.saturating_add(core::cmp::max(end, self.len));
        if end < self.total {
            self.total = end;
        }
    }

    /// The bytes of the slot not written yet: `len` never passes the capacity.
    fn room(&self) -> usize {
        self.capacity().wrapping_sub(self.len)
    }

    /// Where the next byte goes, past the headroom: inside the slot, as `len` is.
    fn write_at(&self) -> usize {
        self.headroom.wrapping_add(self.len)
    }
}

// Every access below reads or writes the slot's memory, which is the session's alone while the
// slot is lent (`BoxedLinkDriver::tx_lend`'s contract: the slot is the session's until
// it is sent or aborted), and a cursor is reached only through a holder that knows the slot is
// still lent: a live lease, or an open slot whose holder vouches for it.
impl TxBuf for FrameCursor {
    type Error = CodecError;

    fn len(&self) -> usize {
        self.len
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: `base` points at a slot of `total` bytes lent to the session alone (see
        // above). `headroom + len <= total` holds by construction: a lent slot's headroom lies in
        // it (`TxLent`) and no write passes `total`.
        unsafe { slice::from_raw_parts(self.base.add(self.headroom), self.len) }
    }

    fn truncate(&mut self, len: usize) {
        if len < self.len {
            self.len = len;
        }
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        if self.room() < bytes.len() {
            return Err(CodecError::BufferOverflow);
        }
        // SAFETY: the destination `[headroom + len, headroom + len + n)` lies in the slot
        // (checked above), the slot is the session's alone (see `as_slice`), and `bytes` is a
        // borrowed slice of the caller's, which cannot overlap a slot the link granted
        // exclusively.
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), self.base.add(self.write_at()), bytes.len());
        }
        // Within the room checked above.
        self.len = self.len.wrapping_add(bytes.len());
        Ok(())
    }

    /// One byte stored directly. The default goes through [`TxBuf::append`] with a
    /// one-byte slice, which is a `memcpy` call for a length the compiler cannot see
    /// is one; a frame's header is written a byte at a time, so that call was paid
    /// several times per message.
    fn append_byte(&mut self, byte: u8) -> Result<(), CodecError> {
        if self.room() < 1 {
            return Err(CodecError::BufferOverflow);
        }
        // SAFETY: the destination byte `headroom + len` lies in the slot (checked above) and
        // the slot is the session's alone (see `as_slice`).
        unsafe {
            self.base.add(self.write_at()).write(byte);
        }
        self.len = self.len.wrapping_add(1);
        Ok(())
    }

    /// The next `n` bytes of the slot as a window: the room is checked once, here.
    fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, CodecError> {
        if self.room() < n {
            return Err(CodecError::BufferOverflow);
        }
        // SAFETY: the window `[headroom + len, headroom + len + n)` lies in the slot (checked
        // above), the slot is the session's alone (see `as_slice`), and the borrow of the
        // window is the borrow of `self`, so nothing else touches the slot while it lives.
        let window = unsafe { slice::from_raw_parts_mut(self.base.add(self.write_at()), n) };
        self.len = self.len.wrapping_add(n);
        Ok(Some(window))
    }

    /// The slot's room left, up to its budget ([`Self::hold_to`]), as one window.
    fn reserve_rest(&mut self) -> Option<&mut [u8]> {
        let n = self.room();
        // SAFETY: the window `[headroom + len, headroom + capacity)` lies in the slot (`len`
        // never passes the capacity), the slot is the session's alone (see `as_slice`), and the
        // borrow of the window is the borrow of `self`, so nothing else touches the slot while
        // it lives.
        let window = unsafe { slice::from_raw_parts_mut(self.base.add(self.write_at()), n) };
        self.len = self.capacity();
        Some(window)
    }
}

/// A lent outbound slot being filled.
///
/// `D` is the driver that lent it: a profile that names its driver at build time gets direct
/// calls through the lease, and the default is the trait object the run-time profiles use. The
/// frame is written through [`Self::frame_mut`].
pub struct TxLease<'a, D: BoxedLinkDriver + ?Sized = dyn BoxedLinkDriver> {
    driver: &'a D,
    slot: TxSlot,
    frame: FrameCursor,
    /// The slot has been handed to the link, or put down as an [`OpenSlot`];
    /// either way dropping the lease must not abort it.
    sent: bool,
}

/// A lent slot with a frame open in it, put down between two calls by a holder that guards it
/// with a lock: the slot's name and its frame's write state, without the borrow of its driver,
/// so it can be kept where a lease cannot be.
///
/// A batch is filled one message per call. The slot's memory does not move while the slot is
/// lent ([`BoxedLinkDriver::tx_lend`]: the session's from the lend to the slot's send or abort),
/// so a holder that knows the slot is still lent writes the next message where the frame lies
/// ([`Self::frame_mut`]) and picks the frame up as a lease ([`TxLease::pick_up`]) only to send
/// it, asking the driver nothing either way. Knowing it is the holder's part, which is why both
/// are `unsafe`.
///
/// The slot is still LENT while this value exists: it must end in
/// [`TxLease::pick_up`] on the driver that lent it, or in [`Self::abort`] on that driver, or be
/// let go by a holder that knows the slot was already given back (the link that lent it went,
/// and gave back what it lent as it went).
#[derive(Debug, PartialEq, Eq)]
#[must_use = "an open slot is still lent: pick it up or abort it on the driver that lent it"]
pub struct OpenSlot {
    slot: TxSlot,
    frame: FrameCursor,
}

// SAFETY: the frame's memory is what the link lent to the session alone, from the grant until
// the slot is sent or aborted (`BoxedLinkDriver::tx_lend`), and an `OpenSlot` is the only
// handle to it while it exists: it is made by consuming the lease ([`TxLease::keep_open`]) and
// ends by being consumed. Moving it to another thread moves the only access with it; nothing is
// shared, so it is `Send` and not `Sync`.
unsafe impl Send for OpenSlot {}

impl OpenSlot {
    /// The slot's name, as the driver that lent it knows it.
    pub fn slot(&self) -> TxSlot {
        self.slot
    }

    /// Frame bytes the slot holds after its headroom.
    pub fn len(&self) -> usize {
        self.frame.len
    }

    /// Nothing written: no frame is open in the slot.
    pub fn is_empty(&self) -> bool {
        self.frame.len == 0
    }

    /// Keep only the first `len` frame bytes: a message written part way is rolled back. A
    /// `len` at or past the frame's changes nothing. Reads and writes none of the slot's memory.
    pub fn truncate(&mut self, len: usize) {
        self.frame.truncate(len);
    }

    /// The frame bytes written so far.
    ///
    /// # Safety
    ///
    /// The slot has been neither sent nor aborted since it was lent, as for [`TxLease::pick_up`].
    pub unsafe fn written(&self) -> &[u8] {
        self.frame.as_slice()
    }

    /// The frame where it lies, to write the next message into, held to the budget its lease
    /// was held to.
    ///
    /// # Safety
    ///
    /// The slot has been neither sent nor aborted since it was lent, as for [`TxLease::pick_up`].
    pub unsafe fn frame_mut(&mut self) -> &mut (dyn TxBuf<Error = CodecError> + '_) {
        &mut self.frame
    }

    /// The slot's bytes past its headroom, up to the budget its lease was held to, to write a
    /// frame into where it lies; how much of it is the frame is told after ([`Self::wrote`]).
    ///
    /// # Safety
    ///
    /// The slot has been neither sent nor aborted since it was lent, as for [`TxLease::pick_up`].
    pub unsafe fn room_mut(&mut self) -> &mut [u8] {
        let frame = &self.frame;
        // SAFETY: `[headroom, headroom + capacity)` lies in the slot (a lent slot's headroom lies
        // in it, `TxLent`), the slot is the session's alone while it is lent (the caller's part),
        // and the borrow of the bytes is the borrow of `self`.
        unsafe { slice::from_raw_parts_mut(frame.base.add(frame.headroom), frame.capacity()) }
    }

    /// [`Self::room_mut`], read.
    ///
    /// # Safety
    ///
    /// As [`Self::room_mut`].
    pub unsafe fn room(&self) -> &[u8] {
        let frame = &self.frame;
        // SAFETY: as `Self::room_mut`.
        unsafe { slice::from_raw_parts(frame.base.add(frame.headroom), frame.capacity()) }
    }

    /// The first `len` bytes past the headroom are the frame, written through
    /// [`Self::room_mut`]: what a send of the slot hands the link. No more than the slot holds.
    /// Reads and writes none of the slot's memory.
    pub fn wrote(&mut self, len: usize) {
        self.frame.len = core::cmp::min(len, self.frame.capacity());
    }

    /// Give the slot back unsent, on `driver`, which must be the driver that lent it.
    pub fn abort<D: BoxedLinkDriver + ?Sized>(self, driver: &D) {
        driver.tx_slot_abort(self.slot);
    }
}

impl<'a, D: BoxedLinkDriver + ?Sized> TxLease<'a, D> {
    /// Ask `driver` to lend a slot for a frame of up to `want` bytes
    /// ([`BoxedLinkDriver::tx_lend`]).
    ///
    /// `None` means encode on the heap: the link lends nothing (the default),
    /// every slot is in flight, or the grant did not describe usable memory.
    // Out of line: every lend path asks here, and a copy inlined into each of them cost more
    // than the call.
    #[inline(never)]
    pub fn acquire(driver: &'a D, want: usize, priority: Priority) -> Option<Self> {
        let lent = driver.tx_lend(want, priority)?;
        // SAFETY: `driver` lent the slot just now, and it is neither sent nor aborted.
        Some(unsafe { Self::lent(driver, lent) })
    }

    /// The lease of a slot `driver` has already lent, as [`Self::acquire`] makes one of what it
    /// is lent: the slot a link lent with its answer of room
    /// ([`BoxedLinkDriver::wait_for_room_lent`]).
    ///
    /// # Safety
    ///
    /// `driver` lent `lent` ([`BoxedLinkDriver::tx_lend`] or
    /// [`BoxedLinkDriver::wait_for_room_lent`]), and the slot has been neither sent nor aborted
    /// since: its memory is then the session's alone, as `lent` says where it is.
    pub(crate) unsafe fn lent(driver: &'a D, lent: TxLent) -> Self {
        Self {
            driver,
            slot: lent.grant.slot,
            frame: FrameCursor {
                base: lent.base,
                total: lent.len,
                headroom: lent.grant.headroom,
                len: 0,
            },
            sent: false,
        }
    }

    /// Put the lease down unwritten and keep its slot lent: the grant it was made of, for a
    /// holder that writes the slot over again from its front. What was written
    /// in the slot is let go of.
    pub fn into_grant(mut self) -> TxSlotGrant {
        self.sent = true;
        TxSlotGrant {
            slot: self.slot,
            headroom: self.frame.headroom,
        }
    }

    /// Put the lease down without settling it, its frame's write state moved whole: the slot
    /// stays lent and keeps its frame, and [`Self::pick_up`] takes it up again without asking
    /// the driver anything.
    pub fn keep_open(mut self) -> OpenSlot {
        self.sent = true;
        OpenSlot {
            slot: self.slot,
            frame: self.frame,
        }
    }

    /// Pick an [`OpenSlot`] up again on `driver`, with its frame as it was put down, asking the
    /// driver nothing.
    ///
    /// # Safety
    ///
    /// `driver` is the driver that lent the slot, and the slot has been neither sent nor aborted
    /// since it was lent: its memory is then still where `open` says and still the session's
    /// alone. A holder knows it by a record of its own that every send or abort of the slot
    /// clears first.
    pub unsafe fn pick_up(driver: &'a D, open: OpenSlot) -> Self {
        Self {
            driver,
            slot: open.slot,
            frame: open.frame,
            sent: false,
        }
    }

    /// The frame, to write into: the slot's memory past the headroom, held to the lease's budget
    /// ([`Self::hold_to`]). Every write into a lent slot goes through it.
    pub fn frame_mut(&mut self) -> &mut (dyn TxBuf<Error = CodecError> + '_) {
        &mut self.frame
    }

    /// Frame bytes written after the headroom.
    pub fn len(&self) -> usize {
        self.frame.len
    }

    /// The slot's bytes past the frame written so far, up to the lease's budget
    /// ([`Self::hold_to`]), to write the frame's next bytes into where they lie; how many of them
    /// were written is told after ([`Self::advance`]). A writer that holds a buffer type of its
    /// own writes the slot through this.
    pub fn rest_mut(&mut self) -> &mut [u8] {
        let frame = &self.frame;
        // SAFETY: `[headroom + len, headroom + capacity)` lies in the slot (`len` never passes the
        // capacity, which ends at the budget), the slot is the session's alone while the lease
        // holds it, and the borrow of the bytes is the borrow of `self`.
        unsafe { slice::from_raw_parts_mut(frame.base.add(frame.write_at()), frame.room()) }
    }

    /// `len` more bytes of the frame were written into [`Self::rest_mut`]: no more than its
    /// room is counted.
    pub fn advance(&mut self, len: usize) {
        let len = core::cmp::min(len, self.frame.room());
        self.frame.len = self.frame.len.wrapping_add(len);
    }

    /// Nothing written yet.
    pub fn is_empty(&self) -> bool {
        self.frame.len == 0
    }

    /// The frame bytes written so far: what the link is handed.
    pub fn as_slice(&self) -> &[u8] {
        self.frame.as_slice()
    }

    /// Keep only the first `len` frame bytes. A `len` at or past the frame's changes nothing.
    pub fn truncate(&mut self, len: usize) {
        self.frame.truncate(len);
    }

    /// How many frame bytes the slot can hold after its headroom.
    pub fn capacity(&self) -> usize {
        self.frame.capacity()
    }

    /// Hold the frame to `end` bytes: a write that would carry it past `end` is refused as one
    /// past the slot is, before a byte of it is copied. The budget is the lease's own room, so a
    /// sender needs no second buffer over the slot to check it. A slot shorter than `end` keeps
    /// its own end, and the bytes already written are never cut. A frame kept open
    /// ([`Self::keep_open`]) keeps the hold.
    pub fn hold_to(&mut self, end: usize) {
        self.frame.hold_to(end);
    }

    /// Hand the written frame to the link and give it the slot. From here the
    /// slot is the link's; it returns to the pool when the bytes are written.
    pub fn send(mut self, reliability: Reliability, priority: Priority) -> LinkSendOutcome {
        self.hand_over(reliability, priority)
    }

    /// [`Self::send`] for a caller that holds the lease by reference (the
    /// session's single emit seam takes `Option<&mut TxLease>` so that the
    /// bytes it needs for compression and the slot it sends are one object).
    /// After this call the slot is the link's: the lease is spent, dropping it
    /// aborts nothing, and writing to it again is a contract violation the
    /// caller has no reason to commit.
    pub(crate) fn hand_over(
        &mut self,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        self.sent = true;
        self.driver.tx_slot_send(
            self.slot,
            self.frame.headroom,
            self.frame.len,
            reliability,
            priority,
        )
    }

    /// [`Self::send`] of a frame the caller can keep, through a reference: `None` where the link
    /// cannot begin it now ([`BoxedLinkDriver::tx_offer`]), the slot still the lease's, so the
    /// caller keeps the frame ([`Self::keep_open`]) or lets the lease give it back; otherwise the
    /// outcome, the slot the link's.
    pub fn offer(
        &mut self,
        reliability: Reliability,
        priority: Priority,
    ) -> Option<LinkSendOutcome> {
        let offered = self.driver.tx_offer(
            self.slot,
            self.frame.headroom,
            self.frame.len,
            reliability,
            priority,
        );
        self.sent = offered.is_some();
        offered
    }

    /// Give the slot back unsent, once, for a caller that holds the lease by reference and is
    /// done with it before the reference goes (the emit seam, which sends a copy of the frame
    /// instead). The lease's drop is the same, for a lease that is let go of.
    pub(crate) fn give_back(&mut self) {
        if !self.sent {
            self.sent = true;
            self.driver.tx_slot_abort(self.slot);
        }
    }
}

impl<D: BoxedLinkDriver + ?Sized> Drop for TxLease<'_, D> {
    fn drop(&mut self) {
        self.give_back();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::sync::atomic::{AtomicUsize, Ordering};

    const SLOTS: usize = 2;
    const SLOT_LEN: usize = 16;
    const HEADROOM: usize = 4;

    /// A link that lends from a small fixed pool and records what it was given.
    struct LendingLink {
        storage: RefCell<[[u8; SLOT_LEN]; SLOTS]>,
        granted: RefCell<[bool; SLOTS]>,
        sent: RefCell<Vec<(usize, Vec<u8>)>>,
        aborts: RefCell<usize>,
        // How many times the lease asked where a slot's memory is: the record
        // that says the `null_storage` answer below was actually given.
        storage_queries: AtomicUsize,
        // Misbehaviour switches for the grant the lease must refuse.
        null_storage: bool,
        headroom: usize,
    }

    impl LendingLink {
        fn new() -> Self {
            Self {
                storage: RefCell::new([[0u8; SLOT_LEN]; SLOTS]),
                granted: RefCell::new([false; SLOTS]),
                sent: RefCell::new(Vec::new()),
                aborts: RefCell::new(0),
                storage_queries: AtomicUsize::new(0),
                null_storage: false,
                headroom: HEADROOM,
            }
        }

        fn free(&self) -> usize {
            self.granted.borrow().iter().filter(|g| !**g).count()
        }
    }

    impl BoxedLinkDriver for LendingLink {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_slot_acquire(&self, want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            // The most a slot can take after the headroom this link names. A
            // headroom past the slot leaves nothing to lend against, but the
            // grant is still made so the lease's own check is what refuses it.
            if want > SLOT_LEN.saturating_sub(self.headroom) {
                return None;
            }
            let mut granted = self.granted.borrow_mut();
            let idx = granted.iter().position(|g| !*g)?;
            granted[idx] = true;
            Some(TxSlotGrant {
                slot: TxSlot(idx as u32),
                headroom: self.headroom,
            })
        }

        fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
            self.storage_queries.fetch_add(1, Ordering::Relaxed);
            if self.null_storage {
                return (ptr::null_mut(), 0);
            }
            let mut storage = self.storage.borrow_mut();
            (storage[slot.0 as usize].as_mut_ptr(), SLOT_LEN)
        }

        fn tx_slot_send(
            &self,
            slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let bytes = self.storage.borrow()[slot.0 as usize][start..start + len].to_vec();
            self.sent.borrow_mut().push((start, bytes));
            // The link owns the slot now and, having "written" it, returns it.
            self.granted.borrow_mut()[slot.0 as usize] = false;
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, slot: TxSlot) {
            *self.aborts.borrow_mut() += 1;
            self.granted.borrow_mut()[slot.0 as usize] = false;
        }
    }

    #[test]
    fn a_frame_written_into_a_lease_is_what_the_link_is_handed() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).expect("a slot is free");
        lease.frame_mut().append(&[1, 2, 3]).unwrap();
        lease.frame_mut().append_byte(4).unwrap();
        assert_eq!(lease.as_slice(), &[1, 2, 3, 4]);
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        // The frame begins after the headroom, and the link was told where.
        assert_eq!(
            *link.sent.borrow(),
            alloc::vec![(HEADROOM, alloc::vec![1, 2, 3, 4])]
        );
        assert_eq!(link.free(), SLOTS, "the sent slot is back in the pool");
        assert_eq!(*link.aborts.borrow(), 0, "a sent slot is never aborted too");
    }

    #[test]
    fn the_links_headroom_is_never_written_by_the_frame() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.frame_mut().append(&[0xEE; 8]).unwrap();
        let slot = lease.slot;
        drop(lease);
        // The first HEADROOM bytes are the link's to write when it takes the
        // slot; encoding must not have touched them.
        assert_eq!(
            &link.storage.borrow()[slot.0 as usize][..HEADROOM],
            &[0u8; HEADROOM]
        );
    }

    #[test]
    fn a_lease_dropped_unsent_gives_the_slot_back_exactly_once() {
        let link = LendingLink::new();
        {
            let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
            lease.frame_mut().append(&[9]).unwrap();
            assert_eq!(link.free(), SLOTS - 1);
        }
        assert_eq!(link.free(), SLOTS, "the dropped lease returned its slot");
        assert_eq!(*link.aborts.borrow(), 1);
        assert!(link.sent.borrow().is_empty(), "nothing reached the link");
    }

    #[test]
    fn a_lease_put_down_as_its_grant_keeps_the_slot_and_is_lent_again_from_its_front() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.frame_mut().append(&[7, 7, 7]).unwrap();
        let grant = lease.into_grant();
        assert_eq!(link.free(), SLOTS - 1, "the grant still holds its slot");
        assert_eq!(
            *link.aborts.borrow(),
            0,
            "putting the lease down aborts nothing"
        );
        assert_eq!(grant.headroom, HEADROOM);
        let lent = TxLent::of(&link, grant).expect("the granted slot is usable");
        // SAFETY: `link` lent the slot, and it was neither sent nor aborted since.
        let mut again = unsafe { TxLease::lent(&link, lent) };
        assert!(again.is_empty(), "the slot is written again from its front");
        again.frame_mut().append(&[1]).unwrap();
        assert_eq!(
            again.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        assert_eq!(*link.sent.borrow(), alloc::vec![(HEADROOM, alloc::vec![1])]);
        assert_eq!(link.free(), SLOTS);
    }

    #[test]
    fn a_grant_that_describes_no_memory_is_given_back_unlent() {
        let mut link = LendingLink::new();
        link.null_storage = true;
        let grant = link.tx_slot_acquire(8, Priority::DEFAULT).unwrap();
        assert!(TxLent::of(&link, grant).is_none());
        assert_eq!(
            *link.aborts.borrow(),
            1,
            "the unusable grant went back at once"
        );
        assert_eq!(link.free(), SLOTS);
    }

    #[test]
    fn an_exhausted_pool_lends_nothing_and_a_freed_slot_is_lent_again() {
        let link = LendingLink::new();
        let a = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        let b = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        assert!(
            TxLease::acquire(&link, 8, Priority::DEFAULT).is_none(),
            "every slot is in flight: the heap path, not an error"
        );
        drop(a);
        assert!(TxLease::acquire(&link, 8, Priority::DEFAULT).is_some());
        drop(b);
    }

    #[test]
    fn a_frame_past_the_slot_is_refused_and_the_lease_stays_usable() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        assert_eq!(lease.capacity(), SLOT_LEN - HEADROOM);
        lease
            .frame_mut()
            .append(&[1; SLOT_LEN - HEADROOM - 1])
            .unwrap();
        assert_eq!(
            lease.frame_mut().append(&[2, 2]),
            Err(CodecError::BufferOverflow)
        );
        // The refusal wrote nothing, so a byte that does fit still lands.
        lease.frame_mut().append_byte(3).unwrap();
        assert_eq!(lease.len(), SLOT_LEN - HEADROOM);
        assert_eq!(*lease.as_slice().last().unwrap(), 3);
    }

    /// A lease held to a budget refuses a write past it and keeps what was written; a budget past
    /// the slot leaves the slot's own end, one below the written bytes cuts none of them, and a
    /// frame kept open is picked up with its hold.
    #[test]
    fn a_lease_held_to_a_budget_refuses_a_write_past_it() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.hold_to(5);
        assert_eq!(lease.capacity(), 5);
        lease.frame_mut().append(&[1, 2, 3]).unwrap();
        assert_eq!(
            lease.frame_mut().append(&[4, 4, 4]),
            Err(CodecError::BufferOverflow)
        );
        assert_eq!(
            lease.as_slice(),
            &[1, 2, 3],
            "the refused write wrote nothing"
        );
        lease.frame_mut().append_byte(4).unwrap();
        let open = lease.keep_open();
        // SAFETY: `link` lent the slot and nothing has sent or aborted it.
        let mut lease = unsafe { TxLease::pick_up(&link, open) };
        lease.frame_mut().append_byte(5).unwrap();
        assert_eq!(
            lease.frame_mut().append_byte(6),
            Err(CodecError::BufferOverflow),
            "the hold came back with the open frame"
        );
        assert!(matches!(
            lease.frame_mut().reserve(1),
            Err(CodecError::BufferOverflow)
        ));
        assert_eq!(lease.as_slice(), &[1, 2, 3, 4, 5]);
        lease.hold_to(2);
        assert_eq!(
            lease.as_slice(),
            &[1, 2, 3, 4, 5],
            "a hold cuts no written byte"
        );
        assert_eq!(lease.capacity(), 5);
        drop(lease);

        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.hold_to(SLOT_LEN * 2);
        assert_eq!(
            lease.capacity(),
            SLOT_LEN - HEADROOM,
            "a budget past the slot leaves the slot's end"
        );
        lease.frame_mut().append(&[7; SLOT_LEN - HEADROOM]).unwrap();
        assert_eq!(
            lease.frame_mut().append_byte(8),
            Err(CodecError::BufferOverflow)
        );
    }

    /// What is written into the rest of a lease and told after joins its frame, from where the
    /// frame stood and up to the lease's budget. Turned red by a rest that starts at the headroom
    /// or runs past the budget, or an advance that counts past the room.
    #[test]
    fn bytes_written_into_the_rest_of_a_lease_join_its_frame() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.hold_to(6);
        lease.frame_mut().append(&[1, 2]).unwrap();
        let rest = lease.rest_mut();
        assert_eq!(rest.len(), 4, "from where the frame stands to the budget");
        rest[..2].copy_from_slice(&[3, 4]);
        lease.advance(2);
        assert_eq!(lease.as_slice(), &[1, 2, 3, 4]);
        lease.advance(9);
        assert_eq!(lease.len(), 6, "no more than the room is counted written");
    }

    /// The rest of a lease is the room up to its budget, one window from where the frame stands,
    /// and what the writer does not fill is given back. Turned red by a `reserve_rest` that
    /// reads the slot's whole length past a hold, or starts the window at the headroom.
    #[test]
    fn the_rest_of_a_lease_is_its_room_up_to_the_budget() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.hold_to(6);
        lease.frame_mut().append(&[1, 2]).unwrap();
        let window = lease
            .frame_mut()
            .reserve_rest()
            .expect("a slot hands its room out");
        assert_eq!(window.len(), 4, "to the budget, not the slot's end");
        window[0] = 3;
        window[1] = 4;
        assert_eq!(lease.len(), 6, "the window counts as written");
        lease.truncate(4);
        assert_eq!(lease.as_slice(), &[1, 2, 3, 4]);
        assert_eq!(
            lease.frame_mut().append(&[5, 6, 7]),
            Err(CodecError::BufferOverflow)
        );
        let _ = lease.send(Reliability::Reliable, Priority::DEFAULT);
        assert_eq!(
            link.sent.borrow()[0].1,
            [1, 2, 3, 4],
            "the bytes the link is handed"
        );
    }

    #[test]
    fn a_request_larger_than_the_slot_is_not_lent() {
        let link = LendingLink::new();
        assert!(TxLease::acquire(&link, SLOT_LEN, Priority::DEFAULT).is_none());
        assert_eq!(link.free(), SLOTS, "a refusal takes no slot");
    }

    #[test]
    fn a_grant_that_describes_no_memory_is_handed_back_and_costs_a_heap_frame() {
        let mut link = LendingLink::new();
        link.null_storage = true;
        assert!(TxLease::acquire(&link, 8, Priority::DEFAULT).is_none());
        assert_eq!(link.free(), SLOTS, "the bad grant was returned, not leaked");
        assert_eq!(*link.aborts.borrow(), 1);

        let mut link = LendingLink::new();
        link.headroom = SLOT_LEN + 1;
        assert!(TxLease::acquire(&link, 0, Priority::DEFAULT).is_none());
        assert_eq!(
            link.free(),
            SLOTS,
            "headroom past the slot was returned too"
        );
        assert_eq!(*link.aborts.borrow(), 1);
    }

    /// A frame kept open between calls is picked up again with its bytes and grows after them,
    /// and no pick-up asks the driver where the slot is: the one question is the grant's. The
    /// control is a second grant, which asks again.
    #[test]
    fn an_open_slot_is_picked_up_again_without_asking_the_driver() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.frame_mut().append(&[1]).unwrap();
        let mut open = lease.keep_open();
        assert_eq!((open.len(), open.is_empty()), (1, false));
        for byte in 2..=5u8 {
            // SAFETY: `link` lent the slot and nothing has sent or aborted it.
            let mut lease = unsafe { TxLease::pick_up(&link, open) };
            lease.frame_mut().append_byte(byte).unwrap();
            open = lease.keep_open();
        }
        assert_eq!(
            link.storage_queries.load(Ordering::Relaxed),
            1,
            "four pick-ups asked the driver nothing"
        );
        assert_eq!(
            *link.aborts.borrow(),
            0,
            "keeping a slot open gives nothing back"
        );
        assert_eq!(link.free(), SLOTS - 1, "and the slot stays lent");
        // SAFETY: as above.
        let lease = unsafe { TxLease::pick_up(&link, open) };
        assert_eq!(lease.as_slice(), &[1, 2, 3, 4, 5]);
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            *link.sent.borrow(),
            alloc::vec![(HEADROOM, alloc::vec![1, 2, 3, 4, 5])]
        );
        assert_eq!((link.free(), *link.aborts.borrow()), (SLOTS, 0));

        // CONTROL: the count is the driver's answers, and a grant asks.
        drop(TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap());
        assert_eq!(link.storage_queries.load(Ordering::Relaxed), 2);
    }

    /// A message written into an open frame where its holder keeps it lands after the frame's
    /// bytes and within the budget the lease was held to, a write rolled back there is gone, and
    /// the frame picked up and sent is what the link is handed: the slot is settled once, and
    /// nothing asks the driver again. Turned red by an `OpenSlot::frame_mut` that writes from the
    /// headroom or drops the hold, or a pick-up that loses what was written in place.
    #[test]
    fn a_frame_written_where_it_is_kept_open_is_what_the_link_is_handed() {
        let link = LendingLink::new();
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).unwrap();
        lease.hold_to(4);
        lease.frame_mut().append(&[1]).unwrap();
        let mut open = lease.keep_open();
        // SAFETY (each block below): `link` lent the slot and nothing has sent or aborted it.
        unsafe { open.frame_mut() }.append(&[2, 3]).unwrap();
        assert_eq!(
            unsafe { open.frame_mut() }.append(&[4, 4]),
            Err(CodecError::BufferOverflow),
            "the hold came along with the open frame"
        );
        assert_eq!(unsafe { open.written() }, &[1, 2, 3]);
        open.truncate(2);
        assert_eq!((open.len(), open.is_empty()), (2, false));
        let lease = unsafe { TxLease::pick_up(&link, open) };
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            *link.sent.borrow(),
            alloc::vec![(HEADROOM, alloc::vec![1, 2])]
        );
        assert_eq!((link.free(), *link.aborts.borrow()), (SLOTS, 0));
        assert_eq!(
            link.storage_queries.load(Ordering::Relaxed),
            1,
            "the grant's question was the only one"
        );
    }

    /// An open slot given up is aborted on its driver exactly once, and a lease picked up from
    /// one and dropped unsent gives the slot back as any lease does.
    #[test]
    fn an_open_slot_aborted_or_dropped_after_its_pick_up_returns_to_the_pool() {
        let link = LendingLink::new();
        let open = TxLease::acquire(&link, 8, Priority::DEFAULT)
            .unwrap()
            .keep_open();
        open.abort(&link);
        assert_eq!((link.free(), *link.aborts.borrow()), (SLOTS, 1));

        let open = TxLease::acquire(&link, 8, Priority::DEFAULT)
            .unwrap()
            .keep_open();
        // SAFETY: `link` lent the slot and nothing has sent or aborted it.
        drop(unsafe { TxLease::pick_up(&link, open) });
        assert_eq!((link.free(), *link.aborts.borrow()), (SLOTS, 2));
        assert!(link.sent.borrow().is_empty());
    }

    /// A driver that does not override the slot methods lends nothing, which is
    /// the guarantee that adding them changed no existing link.
    #[test]
    fn a_link_that_overrides_nothing_lends_nothing() {
        struct Plain;
        impl BoxedLinkDriver for Plain {
            fn send_blocking(&self, _b: &[u8], _r: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: crate::link::CloseWait) {}
        }
        assert!(TxLease::acquire(&Plain, 8, Priority::DEFAULT).is_none());
    }

    /// A link that lends its slot and the slot's memory in one answer (`tx_lend`) is asked that
    /// alone: it grants nothing through the two parts, and the lease is still made, written and
    /// sent from its memory. Turned red by a lease that asks `tx_slot_acquire` or
    /// `tx_slot_storage` instead of `tx_lend`.
    #[test]
    fn a_link_that_lends_in_one_answer_is_asked_nothing_else() {
        struct OneAnswer(LendingLink);
        impl BoxedLinkDriver for OneAnswer {
            fn send_blocking(&self, _b: &[u8], _r: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: crate::link::CloseWait) {}
            fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent> {
                let grant = self.0.tx_slot_acquire(want, priority)?;
                let mut storage = self.0.storage.borrow_mut();
                Some(TxLent {
                    grant,
                    base: storage[grant.slot.0 as usize].as_mut_ptr(),
                    len: SLOT_LEN,
                })
            }
            fn tx_slot_send(
                &self,
                slot: TxSlot,
                start: usize,
                len: usize,
                reliability: Reliability,
                priority: Priority,
            ) -> LinkSendOutcome {
                self.0.tx_slot_send(slot, start, len, reliability, priority)
            }
        }
        let link = OneAnswer(LendingLink::new());
        let mut lease = TxLease::acquire(&link, 8, Priority::DEFAULT).expect("lent in one answer");
        lease.frame_mut().append(&[4, 2]).unwrap();
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            *link.0.sent.borrow(),
            alloc::vec![(HEADROOM, alloc::vec![4, 2])]
        );
        assert_eq!(link.0.storage_queries.load(Ordering::Relaxed), 0);
        assert_eq!(link.0.free(), SLOTS);
    }
}
