// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The samples an advanced subscriber holds back while what comes before them is on its way, each
//! one record of the subscriber's share ([`Record`], the form a cache keeps its samples in), linked
//! in its source's chain in the order its key is read in ([`Order`]). The share is the subscriber's
//! alone, so holding a sample asks no lock of its session's memory.

use core::num::NonZeroU32;
use core::ptr::NonNull;

use wz_heap::tlsf::GRANULE;
use wz_session_core::sink::SampleRef;

use super::state::{numbered_key, sn_follows};
use crate::advanced_cache::records::{at, give, take, CacheTable, Chain, Record};

/// A value of the heap kept by a pointer and given back as this drops. Not a `Box`: a box moved
/// into its owner claims the value as its alone, which ends every pointer into it the owner's
/// handles keep (a hold-back's into its share, a share's into its span).
#[cfg(any(
    test,
    feature = "callback-outlet",
    feature = "cache-heap",
    not(feature = "engine-host")
))]
pub(crate) struct Leaked<T>(NonNull<T>);

#[cfg(any(
    test,
    feature = "callback-outlet",
    feature = "cache-heap",
    not(feature = "engine-host")
))]
impl<T> Leaked<T> {
    /// The value `make` makes in zeroed memory of the heap, where it stays: a long value passes
    /// through no stack, and what `make` leaves as it lies takes no page of the host's.
    ///
    /// # Safety
    /// Once `make` returned, the place it was handed holds a `T`.
    pub(crate) unsafe fn zeroed(make: impl FnOnce(NonNull<T>)) -> Self {
        const { assert!(core::mem::size_of::<T>() != 0, "a value of some bytes") };
        let laid = core::alloc::Layout::new::<T>();
        // SAFETY: the layout is not of no bytes.
        let at = unsafe { alloc::alloc::alloc_zeroed(laid) }.cast::<T>();
        let Some(at) = NonNull::new(at) else {
            alloc::alloc::handle_alloc_error(laid)
        };
        make(at);
        Self(at)
    }

    /// Where the value lies, for as long as this lives.
    pub(crate) fn at(&self) -> NonNull<T> {
        self.0
    }
}

#[cfg(any(
    test,
    feature = "callback-outlet",
    feature = "cache-heap",
    not(feature = "engine-host")
))]
impl<T> Drop for Leaked<T> {
    fn drop(&mut self) {
        // SAFETY: the value `Self::zeroed` made, in a block of the heap's laid for it, given back
        // once, here.
        drop(unsafe { alloc::boxed::Box::from_raw(self.0.as_ptr()) });
    }
}

// SAFETY: the value is this one's alone, as a box's is.
#[cfg(any(
    test,
    feature = "callback-outlet",
    feature = "cache-heap",
    not(feature = "engine-host")
))]
unsafe impl<T: Send> Send for Leaked<T> {}
// SAFETY: as for `Send`.
#[cfg(any(
    test,
    feature = "callback-outlet",
    feature = "cache-heap",
    not(feature = "engine-host")
))]
unsafe impl<T: Sync> Sync for Leaked<T> {}

/// The subscriber's hold-back: its arena, by its address, and where its blocks lie. A handle: every
/// operation reaches the arena for itself alone and forms no reference that outlives it, so a host
/// that reads a kept record with the state let go of reads it while a walk of the state takes and
/// gives other blocks.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    table: NonNull<CacheTable>,
    area: NonNull<u8>,
}

impl Held {
    /// The hold-back over the arena `share` holds; `None` for a share of none.
    ///
    /// # Safety
    /// The arena stays where it is, its blocks standing, and is reached by nothing but the
    /// hold-back while any handle of it, or anything it hands out, lives.
    pub(crate) unsafe fn over(share: &mut Option<CacheTable>) -> Option<Self> {
        let table = share.as_mut()?;
        let area = table.area();
        Some(Self {
            table: NonNull::from(table),
            area,
        })
    }

    /// Where the hold-back's blocks start.
    #[cfg(all(test, feature = "engine-host"))]
    pub(crate) fn first_block_address(&self) -> usize {
        self.area.as_ptr() as usize
    }

    /// Whether `address` lies in the blocks the hold-back's are among.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn holds(&self, address: usize) -> bool {
        // SAFETY: `Self::over`'s; the arena's bounds, which no operation writes.
        let table = unsafe { self.table.as_ref() };
        // The place is only compared with the area's bounds, never read through, so it is named
        // by the area's provenance and not made of the bare number.
        core::num::NonZeroUsize::new(address).is_some_and(|at| table.holds(self.area.with_addr(at)))
    }

    /// Whether `sample` finds no room here however few the others hold: its record is longer than
    /// all that lies between two of `rooms`, every one [`Self::take_room`] handed out, or between
    /// one and an end of the arena.
    // Out of line: only a sample a full hold-back has no room for comes here.
    #[cold]
    #[inline(never)]
    pub(crate) fn is_outgrown_by(
        &self,
        sample: &SampleRef<'_>,
        rooms: impl Iterator<Item = NonNull<u8>> + Clone,
    ) -> bool {
        let Some(bytes) = Record::bytes(sample, 0) else {
            return true;
        };
        // SAFETY: `Self::over`'s; the arena's bounds and the blocks of its rooms, which no
        // operation runs to write meanwhile.
        let table = unsafe { self.table.as_ref() };
        let start = self.area.as_ptr() as usize;
        let end = start + table.area_bytes();
        let spans = rooms.map(|room| {
            // SAFETY: a room lies past the head of its block (`Self::take_room`), which is held for
            // as long as the arena stands.
            let (block, long) = unsafe {
                let block = room.sub(GRANULE);
                (block, table.bytes_of(block))
            };
            let at = block.as_ptr() as usize;
            (at, at + long)
        });
        // From the arena's start on, each time to the nearest room past what was read.
        let mut from = start;
        loop {
            let mut nearest = (end, end);
            for span in spans.clone() {
                if span.0 >= from && span.0 < nearest.0 {
                    nearest = span;
                }
            }
            if nearest.0 - from >= bytes {
                return false;
            }
            if nearest.0 == end {
                return true;
            }
            from = nearest.1;
        }
    }

    /// The arena, for one take or give.
    fn table(&mut self) -> &mut CacheTable {
        // SAFETY: the arena stays where it was laid (`Self::over`), and no reference formed by
        // another operation outlives that operation.
        unsafe { self.table.as_mut() }
    }

    /// `bytes` bytes of the arena on a granule, its taker's for as long as the arena stands and gone
    /// with it: none where it has no block free that long. They lie past the head of their block,
    /// whose words the arena reads as it gives back the blocks beside it.
    pub(crate) fn take_room(&mut self, bytes: usize) -> Option<NonNull<u8>> {
        let (id, _) = take(self.table(), bytes.checked_add(GRANULE)?)?;
        // SAFETY: the block just taken is longer than its head.
        Some(unsafe { at(self.area, id).cast::<u8>().add(GRANULE) })
    }

    /// The key `order` reads off the record `id`: a sequenced source's holds its stamp too
    /// ([`numbered_key`]).
    // Out of line: every walk of a chain by its keys reads them through this one body.
    #[inline(never)]
    pub(super) fn key_at(&self, id: NonZeroU32, order: Order) -> u64 {
        // SAFETY: a record of the hold-back's, kept while its chain or its holder names it.
        let keys = unsafe { Record::keys(at(self.area, id)) };
        match order {
            Order::Sn => numbered_key(keys.0, keys.1),
            #[cfg(feature = "advanced-history")]
            Order::Time => keys.1,
        }
    }

    /// The record after `id` in its chain.
    fn next_at(&self, id: NonZeroU32) -> Option<NonZeroU32> {
        Chain::next(self.area, id)
    }

    /// The first record of `chain`, the one under its least key read in `order`, with its key.
    pub(crate) fn chain_first(&self, chain: &Chain, order: Order) -> Option<(u64, NonZeroU32)> {
        let id = chain.first()?;
        Some((self.key_at(id, order), id))
    }

    /// The record of `chain` held under `key`, read in `order`: a walk of the chain alone, which
    /// stops at the first key past it.
    pub(crate) fn chain_find(&self, chain: &Chain, order: Order, key: u64) -> Option<NonZeroU32> {
        if self.is_past(chain, order, key) {
            return None;
        }
        let mut next = chain.first();
        while let Some(id) = next {
            let held = self.key_at(id, order);
            if order.same(held, key) {
                return Some(id);
            }
            if order.follows(key, held) {
                return None;
            }
            next = self.next_at(id);
        }
        None
    }

    /// Whether `key`, read in `order`, comes after every record of `chain`, as a source's samples
    /// mostly do: known without a walk of the chain.
    fn is_past(&self, chain: &Chain, order: Order, key: u64) -> bool {
        chain
            .last()
            .is_some_and(|last| order.follows(self.key_at(last, order), key))
    }

    /// Hold `sample` in `chain`, after every record of the chain whose key read in `order` is
    /// at most its own: `false` when the arena has no block free that holds it.
    pub(crate) fn hold_in(
        &mut self,
        chain: &mut Chain,
        order: Order,
        sample: &SampleRef<'_>,
    ) -> bool {
        let Some((id, room)) = Record::bytes(sample, 0).and_then(|bytes| take(self.table(), bytes))
        else {
            return false;
        };
        // SAFETY: the block was taken for this record, and nothing else reaches it until it is
        // linked.
        if !unsafe { Record::write(at(self.area, id), room, sample, 0) } {
            self.let_go(Kept(id));
            return false;
        }
        let key = self.key_at(id, order);
        let (mut before, mut next) = if self.is_past(chain, order, key) {
            (chain.last(), None)
        } else {
            (None, chain.first())
        };
        while let Some(held) = next {
            if order.follows(key, self.key_at(held, order)) {
                break;
            }
            before = Some(held);
            next = self.next_at(held);
        }
        chain.link_after(self.area, before, id);
        true
    }

    /// Let the record `id` of `chain` go, taken out of the chain.
    pub(crate) fn chain_let_go(&mut self, chain: &mut Chain, id: NonZeroU32) {
        let kept = self.chain_unlink(chain, id);
        self.let_go(kept);
    }

    /// Take the record `id` out of `chain`, kept apart from every chain by the token answered.
    pub(crate) fn chain_unlink(&mut self, chain: &mut Chain, id: NonZeroU32) -> Kept {
        chain.unlink(self.area, id);
        Kept(id)
    }

    /// Let every record of `chain` go: the source that held them goes.
    #[cfg(feature = "advanced-retention")]
    pub(crate) fn chain_let_go_all(&mut self, chain: &mut Chain) {
        while let Some(id) = chain.pop(self.area) {
            self.let_go(Kept(id));
        }
    }

    /// Let the record `kept` holds go.
    pub(crate) fn let_go(&mut self, kept: Kept) {
        // SAFETY: the record's block was taken by [`Self::hold_in`] and left its chain with the
        // token, given up here.
        unsafe { give(self.table(), kept.0) };
    }

    /// The record of `chain` at `id`, read where it lies for as long as the chain is borrowed: a
    /// test's look at what a chain holds, as the machine reads a record only as it hands it on.
    #[cfg(test)]
    pub(crate) fn chained<'c>(&self, _chain: &'c Chain, id: NonZeroU32) -> SampleRef<'c> {
        // SAFETY: a record the chain holds while it is borrowed.
        unsafe { Record::view(at(self.area, id)) }
    }

    /// The record `kept` holds, read where it lies for as long as the token is borrowed: its
    /// holder's alone, so it is read with nothing else held.
    pub(crate) fn read<'k>(&self, kept: &'k Kept) -> SampleRef<'k> {
        // SAFETY: a record its token keeps while it is borrowed.
        unsafe { Record::view(at(self.area, kept.0)) }
    }
}

/// A record kept apart from every source's chain, held by this token alone: what a drain took out
/// of its source's chain, until its host handed it on. Read only through it ([`Held::read`]) and
/// let go of by giving it up ([`Held::let_go`]).
#[must_use = "a kept record is let go of, or its block stays taken"]
pub(crate) struct Kept(NonZeroU32);

/// Which number of its records orders what one source holds: a sample's sequence number, or its
/// timestamp's time.
#[derive(Clone, Copy)]
pub(crate) enum Order {
    Sn,
    #[cfg(feature = "advanced-history")]
    Time,
}

impl Order {
    /// Whether two keys read in this order are one place in it: one sequence number, whatever the
    /// stamps beside it.
    fn same(self, one: u64, other: u64) -> bool {
        match self {
            Self::Sn => one as u32 == other as u32,
            #[cfg(feature = "advanced-history")]
            Self::Time => one == other,
        }
    }

    /// Whether the key `later` comes after `earlier` read in this order: a sequence number on its
    /// ring ([`sn_follows`]), so a chain held across `u32::MAX` keeps the order its source sent
    /// it in; a time as a plain number.
    fn follows(self, earlier: u64, later: u64) -> bool {
        match self {
            // The two keys were read off a record's `u32` (`Held::key_at`).
            Self::Sn => sn_follows(earlier as u32, later as u32),
            #[cfg(feature = "advanced-history")]
            Self::Time => later > earlier,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advanced_cache::records::tests::{block_holding, Span as Memory};
    use alloc::vec::Vec;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample::{QosLevel, SampleKind, SourceInfo};

    /// The block a sample [`numbered`] makes takes.
    fn block() -> usize {
        block_holding(&numbered(1).record())
    }

    /// An arena of some bytes of blocks, and the share over it.
    struct Span {
        _memory: Memory,
        share: alloc::boxed::Box<Option<CacheTable>>,
    }

    impl Span {
        /// A share whose blocks are `blocks` bytes.
        fn of(blocks: usize) -> Self {
            let mut memory = Memory::of_blocks(blocks);
            let table = memory.table();
            Self {
                _memory: memory,
                share: alloc::boxed::Box::new(Some(table)),
            }
        }

        /// The hold-back over the share.
        fn held(&mut self) -> Held {
            // SAFETY: the share stays in its box, reached by nothing but the hold-back, while the
            // span stands.
            unsafe { Held::over(&mut self.share) }.expect("a share")
        }
    }

    impl Held {
        /// How many bytes of the share no record holds.
        fn free(&self) -> usize {
            // SAFETY: no operation of the hold-back runs meanwhile.
            unsafe { self.table.as_ref() }.free_bytes()
        }
    }

    /// A sample on `k/a` numbered `sn` by one publisher, one byte of payload.
    fn numbered(sn: u32) -> wz_session_core::sample::Sample {
        let mut sample = wz_session_core::sample::Sample::new_put("k/a", alloc::vec![sn as u8]);
        sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
        sample
    }

    /// Hold `sample` in `chain` by its sequence number.
    fn hold(held: &mut Held, chain: &mut Chain, sample: &wz_session_core::sample::Sample) -> bool {
        held.hold_in(chain, Order::Sn, &sample.record())
    }

    /// The sequence numbers `chain` hands on, first to last, each record let go as it goes.
    fn handed(held: &mut Held, chain: &mut Chain) -> Vec<u64> {
        let mut sns = Vec::new();
        while let Some((sn, id)) = held.chain_first(chain, Order::Sn) {
            sns.push(sn);
            held.chain_let_go(chain, id);
        }
        sns
    }

    /// A share of none makes no hold-back. Turned red by a hold-back over nothing.
    #[test]
    fn a_share_of_none_makes_no_hold_back() {
        // SAFETY: the share is the test's and holds no arena.
        assert!(unsafe { Held::over(&mut None) }.is_none());
    }

    /// A held record reads back every part it came with, its key included, and is reached by its
    /// number and by its time alike. Turned red by a part the hold drops, or a key read from
    /// another's place.
    #[test]
    fn a_held_record_reads_back_whole() {
        let mut span = Span::of(1024);
        let mut held = span.held();
        let zid = [0xA5u8; 16];
        let source = SourceInfo::new(&zid, 9, 41);
        let payload = [0x5Au8; 150];
        let key = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES);
        let view = SampleRef {
            attachment: Some(b"att"),
            timestamp: Some((0x1234_5678_9ABC_DEF0, &zid[..])),
            source_info: Some(source.view()),
            encoding: Some((5, Some(b"schema"))),
            qos: Some(QosLevel::from_raw(3)),
            ..SampleRef::new(&key, &payload, SampleKind::Put, Reliability::BestEffort)
        };
        let mut chain = Chain::default();
        assert!(held.hold_in(&mut chain, Order::Sn, &view));
        let (sn, id) = held.chain_first(&chain, Order::Sn).expect("a held record");
        assert_eq!(sn, numbered_key(41, 0x1234_5678_9ABC_DEF0));
        #[cfg(feature = "advanced-history")]
        assert_eq!(
            held.chain_first(&chain, Order::Time),
            Some((0x1234_5678_9ABC_DEF0, id))
        );
        let record = held.chained(&chain, id);
        assert_eq!((record.keyexpr, record.payload), (&key[..], &payload[..]));
        assert_eq!(record.attachment, Some(&b"att"[..]));
        assert_eq!(record.encoding, Some((5, Some(&b"schema"[..]))));
        assert_eq!(record.timestamp, Some((0x1234_5678_9ABC_DEF0, &zid[..])));
        let source = record.source_info.expect("the record keeps its source");
        assert_eq!((source.eid(), source.sn()), (9, 41));
        assert_eq!(record.qos.map(|qos| qos.raw), Some(3));
        assert!(matches!(record.reliability, Reliability::BestEffort));
        assert!(matches!(record.kind, SampleKind::Put));
    }

    /// A sample too long for the bytes free is refused, takes none and lets no held record go.
    /// Turned red by a hold that frees a record for room.
    #[test]
    fn a_sample_too_long_for_the_free_bytes_is_refused_and_takes_none() {
        let mut span = Span::of(2 * block());
        let mut held = span.held();
        let mut chain = Chain::default();
        assert!(hold(&mut held, &mut chain, &numbered(1)));
        let free = held.free();
        let long = wz_session_core::sample::Sample::new_put("k/a", alloc::vec![0u8; block()]);
        assert!(!hold(&mut held, &mut chain, &long));
        assert_eq!(held.free(), free, "nothing taken");
        assert_eq!(handed(&mut held, &mut chain), [1], "the held record stays");
        assert_eq!(held.free(), 2 * block(), "every block comes back");
    }

    /// Two sources' held samples, taken as they arrived, are handed per source in sequence order:
    /// each source's chain holds its own records alone. Turned red by a chain linked out of key
    /// order, or one walked past another source's record.
    #[test]
    fn two_sources_interleaved_are_handed_each_in_its_order() {
        let mut span = Span::of(8 * block());
        let mut held = span.held();
        let (mut a, mut b) = (Chain::default(), Chain::default());
        for (in_a, sn) in [
            (true, 5),
            (false, 2),
            (true, 3),
            (false, 9),
            (true, 4),
            (false, 1),
        ] {
            let chain = if in_a { &mut a } else { &mut b };
            assert!(hold(&mut held, chain, &numbered(sn)));
        }
        assert_eq!((a.len(), b.len()), (3, 3));
        assert!(
            held.chain_find(&b, Order::Sn, 9).is_some(),
            "found in its own chain"
        );
        assert!(
            held.chain_find(&a, Order::Sn, 9).is_none(),
            "and not in the other's"
        );
        assert_eq!(handed(&mut held, &mut a), [3, 4, 5]);
        assert_eq!(handed(&mut held, &mut b), [1, 2, 9]);
        assert_eq!(held.free(), 8 * block(), "every record was let go");
    }

    /// Room taken among held records is its taker's to its last byte, whatever is written there: the
    /// records beside it are let go of, before it and after it, and their blocks join and are taken
    /// again. Turned red by room that starts at its block's head, whose size the arena reads of what
    /// the taker wrote.
    #[test]
    fn room_taken_among_held_records_leaves_the_blocks_beside_it_whole() {
        const ROOM: usize = 5 * GRANULE;
        let mut span = Span::of(8 * block() + ROOM + GRANULE);
        let mut held = span.held();
        let whole = held.free();
        for fill in [0u8, 0xA5, 0xFF] {
            let mut chain = Chain::default();
            for sn in 1..=3 {
                assert!(hold(&mut held, &mut chain, &numbered(sn)));
            }
            let room = held.take_room(ROOM).expect("room of the arena");
            assert!((room.as_ptr() as usize).is_multiple_of(GRANULE));
            // SAFETY: so many bytes, the test's alone.
            unsafe { room.write_bytes(fill, ROOM) };
            for sn in 4..=6 {
                assert!(hold(&mut held, &mut chain, &numbered(sn)));
            }
            assert_eq!(handed(&mut held, &mut chain), [1, 2, 3, 4, 5, 6]);
            assert_eq!(held.free(), whole - ROOM - GRANULE, "all but the room");
            // SAFETY: as above.
            let bytes = unsafe { core::slice::from_raw_parts(room.as_ptr(), ROOM) };
            assert!(bytes.iter().all(|&byte| byte == fill), "the taker's alone");
            // SAFETY: the room's block, taken once and read no more.
            unsafe { held.table().give(room.sub(GRANULE)) };
            assert_eq!(held.free(), whole);
        }
    }

    /// Room taken of the share is no sample's for as long as the share stands: a sample is too long
    /// for it once it is longer than each part the rooms leave, however many bytes they leave
    /// together, and one as long as such a part is held once the others left theirs. Turned red by
    /// the share's whole length read, or the sum of what is left.
    #[test]
    fn a_sample_is_too_long_for_a_share_by_the_longest_part_its_rooms_leave() {
        const ROOM: usize = 5 * GRANULE;
        let of_blocks = |blocks: usize| {
            let mut sample = numbered(1);
            sample.payload = alloc::vec![0u8; 1 + (blocks - 1) * block()].into();
            sample
        };
        let outgrown = |held: &Held, blocks, rooms: &[NonNull<u8>]| {
            held.is_outgrown_by(&of_blocks(blocks).record(), rooms.iter().copied())
        };
        for before in [3, 5] {
            let mut span = Span::of(8 * block() + ROOM + GRANULE);
            let mut held = span.held();
            assert!(!outgrown(&held, 8, &[]), "with no room taken, the whole");
            let mut chain = Chain::default();
            for sn in 1..=before {
                assert!(hold(&mut held, &mut chain, &numbered(sn)));
            }
            let room = held.take_room(ROOM).expect("room of the arena");
            assert!(!outgrown(&held, 5, &[room]), "five blocks lie together");
            assert!(outgrown(&held, 6, &[room]), "eight, but no six together");
            assert_eq!(handed(&mut held, &mut chain).len(), before as usize);
            assert_eq!(held.free(), 8 * block(), "CONTROL: all but the room");
            assert!(!hold(&mut held, &mut chain, &of_blocks(6)), "as it says");
            assert!(hold(&mut held, &mut chain, &of_blocks(5)), "as it says");
        }
    }

    /// A source let go of frees its chain's records once, and the other source's chain stands.
    /// Turned red by a record of the chain left held, or one of another chain let go with it.
    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_source_let_go_of_frees_its_chains_records_once() {
        let mut span = Span::of(8 * block());
        let mut held = span.held();
        let (mut gone, mut stays) = (Chain::default(), Chain::default());
        for sn in [3, 1, 2] {
            assert!(hold(&mut held, &mut gone, &numbered(sn)));
        }
        assert!(hold(&mut held, &mut stays, &numbered(7)));
        held.chain_let_go_all(&mut gone);
        assert_eq!(gone.len(), 0);
        assert!(held.chain_first(&gone, Order::Sn).is_none());
        let one = 7 * block();
        assert_eq!(held.free(), one, "only the other source's record stands");
        assert_eq!(handed(&mut held, &mut stays), [7]);
    }

    /// A record taken out of its chain is held by its token and reads back unchanged through it
    /// while other records are taken and given beside it; its block comes back once it is let go
    /// of. Turned red by a take that reuses a kept record's block, or an unlink that leaves the
    /// record in its chain.
    #[test]
    fn a_kept_record_reads_back_unchanged_while_others_are_taken_and_given() {
        let mut span = Span::of(4 * block());
        let mut held = span.held();
        let mut chain = Chain::default();
        assert!(hold(&mut held, &mut chain, &numbered(1)));
        let (_, id) = held
            .chain_first(&chain, Order::Sn)
            .expect("the record is held");
        let kept = held.chain_unlink(&mut chain, id);
        assert_eq!(chain.len(), 0, "the record left its chain");
        let mut written = 0;
        for sn in 2..40 {
            if hold(&mut held, &mut chain, &numbered(sn)) {
                written += 1;
                let (_, id) = held.chain_first(&chain, Order::Sn).expect("just held");
                held.chain_let_go(&mut chain, id);
            }
        }
        assert!(
            written >= 6,
            "CONTROL: records were taken and given beside the kept one"
        );
        assert_eq!(held.free(), 3 * block(), "the kept record's block is taken");
        let read = held.read(&kept);
        assert_eq!((read.keyexpr, read.payload), ("k/a", &[1u8][..]));
        held.let_go(kept);
        assert_eq!(held.free(), 4 * block(), "let go of, its block comes back");
    }
}
