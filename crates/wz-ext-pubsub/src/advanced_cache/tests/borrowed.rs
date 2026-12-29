// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The caches of a session in the bytes its subscribers do not hold: what they borrow, and what they
//! keep once a subscriber has its own back.

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_heap::tlsf::{GRANULE, LEAST_BLOCK};
use wz_session_core::cache_arena::{table_bytes, CacheLate, HOLD_BACK_BYTES};
use wz_session_core::held_place::{HoldBackPlace, SparePlaces, TableLate};

use super::*;

/// The place of a subscriber of a test's, whose object is nine words.
const PLACE: &HoldBackPlace = &HoldBackPlace::past(Layout::new::<[u64; 9]>());

/// What a test's subscriber writes over the bytes that are its own.
const THEIRS: u8 = 0xEE;

/// The places of a session's subscribers and the memory of its caches past them, as its open lays them.
pub(in crate::advanced_cache) struct Session {
    pub(in crate::advanced_cache) memory: CacheMemoryAt,
    places: NonNull<u8>,
    _words: Vec<u128>,
}

// SAFETY: a place is reached by the thread that holds it alone, and the memory under its lock.
unsafe impl Sync for Session {}

impl Session {
    /// A session of `count` places and `bytes` of its caches' own.
    pub(in crate::advanced_cache) fn of(count: usize, bytes: usize) -> Self {
        let at = (count * PLACE.layout().size()).next_multiple_of(16);
        let len = CacheMemory::HEAD.size() + table_bytes(bytes);
        let mut words = vec![0u128; (at + len).div_ceil(16)];
        let places = NonNull::from(&mut words[..]).cast::<u8>();
        // SAFETY: the words lie on a granule, zero, and outlive the memory, which alone uses them but for
        // the places it is told are held.
        let memory = unsafe {
            let spare = SparePlaces::new(places, count, PLACE, TableLate::WHOLE);
            let place = NonNull::slice_from_raw_parts(places.add(at), len);
            CacheMemoryAt::new(CacheMemory::make_in(place, CacheLate::WHOLE, Some(spare)))
        };
        Self {
            memory,
            places,
            _words: words,
        }
    }

    /// The place `index`.
    pub(in crate::advanced_cache) fn place(&self, index: usize) -> NonNull<u8> {
        // SAFETY: a place of the table's.
        unsafe { self.places.add(index * PLACE.layout().size()) }
    }

    /// The bytes a subscriber in the place `index` holds samples back in.
    fn bytes_in(&self, index: usize) -> *mut [u8] {
        // SAFETY: as above; the bytes lie in the place.
        unsafe { PLACE.span(self.place(index)).0 }.as_ptr()
    }

    /// Declare a subscriber in the place `index`, which writes over every byte that is its own.
    fn hold(&self, index: usize) {
        assert!(self.memory.get().hold_place(self.place(index)));
        // SAFETY: the bytes are the holder's from here.
        unsafe { &mut *self.bytes_in(index) }.fill(THEIRS);
    }

    /// The subscriber in the place `index` goes, having read its bytes as it wrote them.
    fn give(&self, index: usize) {
        // SAFETY: the bytes are the holder's until they are given.
        let theirs = unsafe { &*self.bytes_in(index) };
        assert!(*theirs == *vec![THEIRS; theirs.len()], "{index}");
        self.memory.get().give_place(self.place(index));
    }

    /// A cache of `depth` samples declared in the session.
    fn declare(&self, depth: usize) -> CacheIn {
        let config = CacheConfig {
            max_samples: depth,
            ..CacheConfig::default()
        };
        let rows = self.memory.get().declare(config, Overflow::EvictOldest);
        CacheIn::new(rows.expect("a cache is declared"), self.memory)
    }

    fn free(&self) -> usize {
        self.memory.get().free()
    }

    /// The bytes of samples a place keeps that touches no other the caches have.
    fn room(&self) -> usize {
        let before = self.bytes_in(0).cast::<u8>() as usize - self.places.as_ptr() as usize;
        (before + HOLD_BACK_BYTES) / GRANULE * GRANULE - LEAST_BLOCK
    }

    fn is_borrowing(&self) -> bool {
        self.memory
            .get()
            .with_table(|table| table.is_borrowing())
            .expect("an arena")
    }
}

/// The payload of the sample `sn` of `size` bytes.
fn payload(sn: u32, size: usize) -> Vec<u8> {
    vec![sn as u8; size]
}

/// Admit the sample `sn` of `size` bytes.
fn admit(cache: &CacheIn, sn: u32, size: usize) -> CacheRoom {
    cache
        .check_room(&numbered_body(&payload(sn, size)))
        .expect("its put goes on")
}

/// Keep the sample `sn` of `size` bytes in the room it was admitted to.
fn keep_in(cache: &CacheIn, room: CacheRoom, sn: u32, size: usize) {
    let time = TimestampHint::new(1, &[1]).expect("a short id");
    let source = SourceInfo::new(&[7], 9, sn);
    cache.keep(
        room,
        &numbered_body(&payload(sn, size)),
        Some(source.view()),
        &time,
    );
}

fn put(cache: &CacheIn, sn: u32, size: usize) {
    keep_in(cache, admit(cache, sn, size), sn, size);
}

/// The numbers of the samples `cache` keeps, oldest first, each read back whole.
fn kept(session: &Session, cache: &CacheIn, size: usize) -> Vec<u32> {
    let mut kept = Vec::new();
    session.memory.get().with_table(|table| {
        cache.rows().queue.each_at(table, &mut |record| {
            // SAFETY: a record the cache keeps, read under the memory's lock.
            let sample = unsafe { records::Record::view(record) };
            let sn = sample.source_info.map_or(u32::MAX, |by| by.sn());
            assert_eq!(sample.payload.len(), size, "{sn}");
            assert!(sample.payload.iter().all(|&byte| byte == sn as u8), "{sn}");
            kept.push(sn);
        });
    });
    kept
}

/// The newest `count` of `puts` numbers.
fn newest(puts: u32, count: usize) -> Vec<u32> {
    (puts - count as u32..puts).collect()
}

/// One cache alone keeps as many samples as its own bytes and those of every place no subscriber holds
/// have room for, and one whose samples fit its own borrows none. Turned red by a cache that lets its
/// oldest go while a place is nobody's.
#[test]
#[cfg_attr(
    miri,
    ignore = "tens of thousands of puts; the other tests read the same bodies"
)]
fn one_cache_keeps_what_the_places_nobody_holds_have_room_for() {
    const PLACES: usize = 8;
    for (puts, size) in [(2_000u32, 20_000), (60_000, 100), (2_000, 1_000)] {
        let session = Session::of(PLACES, 4 << 20);
        let cache = session.declare(puts as usize);
        let own = session.free();
        put(&cache, 0, size);
        let block = own - session.free();
        for sn in 1..puts {
            put(&cache, sn, size);
        }
        let each = session.room() / block;
        let room = own / block + PLACES * each;
        assert_eq!(
            session.is_borrowing(),
            own / block < puts as usize,
            "{size}"
        );
        let kept = kept(&session, &cache, size);
        assert_eq!(kept, newest(puts, room.min(puts as usize)), "{size}");
    }
}

/// Samples longer than a place are kept as many as lie one after another in the caches' own bytes and in
/// every run of places nobody holds, one longer than the caches' own among them; a subscriber takes a
/// place from the middle of a run, the samples left the newest and whole, and the run is whole again
/// once it is gone. Turned red by a sample held to the bytes of one place, a place given up under a
/// sample that starts before it, or a run that stays parted.
#[test]
#[cfg_attr(
    miri,
    ignore = "a hundred megabytes of samples; the random test reads the same bodies"
)]
fn a_cache_keeps_samples_longer_than_a_place_across_places_that_touch() {
    const PLACES: usize = 32;
    const SUBSCRIBERS: usize = 8;
    const LONG: usize = HOLD_BACK_BYTES + HOLD_BACK_BYTES / 20;
    const FEW: u32 = 20;
    let session = Session::of(PLACES, 4 * HOLD_BACK_BYTES);
    let cache = session.declare(1_000);
    let own = session.free();
    put(&cache, 0, LONG);
    let block = own - session.free();
    for sn in 1..FEW {
        put(&cache, sn, LONG);
    }
    assert_eq!(kept(&session, &cache, LONG), newest(FEW, FEW as usize));
    for index in 0..SUBSCRIBERS {
        session.hold(index);
    }
    assert_eq!(kept(&session, &cache, LONG), newest(FEW, FEW as usize));

    let run = |places: usize| (places - 1) * PLACE.layout().size() + session.room();
    let mut puts = FEW;
    let mut fill = |more: u32| {
        for _ in 0..more {
            put(&cache, puts, LONG);
            puts += 1;
        }
        let now = kept(&session, &cache, LONG);
        assert_eq!(now, newest(puts, now.len()), "its newest without a hole");
        now.len()
    };
    let most = own / block + run(PLACES - SUBSCRIBERS) / block;
    assert_eq!(fill(2 * PLACES as u32), most);
    let middle = SUBSCRIBERS + (PLACES - SUBSCRIBERS) / 2;
    session.hold(middle);
    let parted = fill(0);
    assert!(most - parted <= 4, "{parted} of {most}");
    let halves = run(middle - SUBSCRIBERS) / block + run(PLACES - middle - 1) / block;
    assert_eq!(fill(2 * PLACES as u32), own / block + halves);
    session.give(middle);
    // The blocks of the two halves lie at two distances from the run's end.
    let again = fill(2 * PLACES as u32);
    assert!(again + 1 >= most, "one run again: {again} of {most}");

    const LONGEST: usize = 4 * HOLD_BACK_BYTES + HOLD_BACK_BYTES / 8;
    let other = session.declare(10);
    put(&other, 7, LONGEST);
    assert_eq!(kept(&session, &other, LONGEST), [7]);
    fill(0);
    other.retract();
    for index in SUBSCRIBERS..PLACES {
        session.hold(index);
    }
    assert_eq!(fill(1), own / block);
    for index in 0..PLACES {
        session.give(index);
    }
    assert_eq!(fill(2 * PLACES as u32), own / block + run(PLACES) / block);
}

/// Samples a place alone holds one or two of lie across places that touch, so no more than a sample's
/// bytes are left of them all. Turned red by a cache that leaves what is past the last whole sample of
/// each place.
#[test]
#[cfg_attr(
    miri,
    ignore = "tens of megabytes of samples; the random test reads the same bodies"
)]
fn a_cache_leaves_no_rest_of_a_place_a_sample_would_mostly_fill() {
    const PLACES: usize = 16;
    for size in [HOLD_BACK_BYTES * 4 / 7, HOLD_BACK_BYTES * 2 / 7] {
        let session = Session::of(PLACES, 4 * HOLD_BACK_BYTES);
        let cache = session.declare(1_000);
        let own = session.free();
        put(&cache, 0, size);
        let block = own - session.free();
        for sn in 1..100 {
            put(&cache, sn, size);
        }
        let run = (PLACES - 1) * PLACE.layout().size() + session.room();
        let kept = kept(&session, &cache, size);
        assert_eq!(kept, newest(100, own / block + run / block), "{size}");
    }
}

/// A subscriber is declared where a put is under way that no other place has room for: the put goes out
/// and keeps nothing, or is withdrawn, and one beside it keeps its room. Turned red by a subscriber
/// refused for a put, a sample written over the subscriber's place, or a block lost.
#[test]
fn a_put_the_rest_has_no_room_for_gives_way_to_a_subscriber() {
    const LONG: usize = HOLD_BACK_BYTES + HOLD_BACK_BYTES / 20;
    let session = Session::of(3, 64 * 1024);
    let whole = session.free();
    for keeps in [true, false] {
        let cache = session.declare(10);
        let (long, short) = (admit(&cache, 1, LONG), admit(&cache, 2, 4_000));
        session.hold(1);
        session.hold(2);
        if keeps {
            keep_in(&cache, long, 1, LONG);
        } else {
            cache.withdraw(long);
        }
        keep_in(&cache, short, 2, 4_000);
        assert_eq!(kept(&session, &cache, 4_000), [2]);
        let moved = session.memory.get().with_table(|table| {
            records::recount(table);
            records::puts_moved(table)
        });
        assert_eq!(moved, Some(0));
        cache.retract();
        session.hold(0);
        assert_eq!(session.free(), whole, "every block comes back");
        for index in 0..3 {
            session.give(index);
        }
    }
}

/// What a subscriber's declaration does under the memory's lock is as much as its place has samples,
/// however many the caches keep beyond it, and so with samples of many lengths. Turned red by a walk of a
/// cache's samples, or of the arena's blocks, for the ones that lie in a place.
#[test]
#[cfg_attr(
    miri,
    ignore = "tens of thousands of puts; the random test reads the same bodies"
)]
fn a_declaration_touches_no_more_samples_than_its_place_has() {
    let touched = |places: usize, sizes: &[usize]| {
        let session = Session::of(places, 4 * HOLD_BACK_BYTES);
        let cache = session.declare(1_000_000);
        let least = sizes.iter().min().expect("a size");
        let puts = (places + 4) * HOLD_BACK_BYTES / least;
        for sn in 0..puts {
            put(&cache, sn as u32, sizes[sn % sizes.len()]);
        }
        let mut most = 0;
        for index in 0..places / 2 {
            let before = records::tests::TOUCHED.get();
            session.hold(index);
            most = most.max(records::tests::TOUCHED.get() - before);
            put(&cache, 0, *least);
        }
        most
    };
    for sizes in [&[2_000][..], &[2_000, 5_000, 12_000]] {
        let (few, many) = (touched(4, sizes), touched(24, sizes));
        assert!(many <= few + few / 2, "{sizes:?}: {few} {many}");
    }
}

/// What a put does under the memory's lock is as much as its own length asks, however many samples the
/// caches of its session keep: here the puts of a cache that comes to its share of a memory another
/// filled, a third's samples between those that go for it, which lose none. Turned red by a put that walks
/// every sample, or moves them all together, to find room.
#[test]
#[cfg_attr(
    miri,
    ignore = "thousands of puts; the random test reads the same bodies"
)]
fn a_put_touches_no_more_samples_than_its_length_asks() {
    const SHORT: usize = 900;
    const BETWEEN: usize = 60;
    let touched = |places: usize, long: usize| {
        let session = Session::of(places, 4 * HOLD_BACK_BYTES);
        let [fills, between, comes] = [(); 3].map(|()| session.declare(1_000_000));
        let whole = session.free() + places * session.room();
        let puts = (whole / SHORT) as u32;
        for sn in 0..puts {
            put(&fills, sn, SHORT);
            if sn % 2 == 0 {
                put(&between, sn, BETWEEN);
            }
        }
        let mut most = 0;
        let comes_to = whole / 3 / long * 9 / 10;
        for sn in 0..comes_to {
            let before = records::tests::TOUCHED.get();
            put(&comes, sn as u32, long);
            most = most.max(records::tests::TOUCHED.get() - before);
        }
        let came = kept(&session, &comes, long);
        assert_eq!(came, newest(comes_to as u32, comes_to), "its share");
        let stay = kept(&session, &between, BETWEEN).len();
        assert_eq!(stay, puts.div_ceil(2) as usize, "within its share");
        most
    };
    for long in [2_000, 11_000] {
        let (few, many) = (touched(4, long), touched(20, long));
        assert!(many <= few + few / 2, "{long}: {few} {many}");
    }
}

/// Subscribers declared where the caches lie each have every byte of their place, the caches keeping
/// what the rest has room for: one within its share loses nothing, the one furthest past it its oldest
/// and no more than its room asks; and what the subscribers give back is borrowed again. Turned red by a
/// place given up with a sample in it, one let go of that had room elsewhere, or a place given back that
/// no put borrows.
#[test]
#[cfg_attr(
    miri,
    ignore = "thousands of puts; the other tests read the same bodies"
)]
fn subscribers_take_their_places_back_and_the_caches_keep_the_rest() {
    const PLACES: usize = 4;
    const LONG: usize = 20_000;
    const PUTS: u32 = 700;
    let session = Session::of(PLACES, 2 << 20);
    let declare = || {
        let long = session.declare(PUTS as usize);
        (
            long,
            [4_000, 90, 10].map(|size| (session.declare(100), size)),
        )
    };
    let fill = |(long, short): &(CacheIn, [(CacheIn, usize); 3])| {
        for sn in 0..PUTS {
            put(long, sn, LONG);
            if sn < 100 {
                for (cache, size) in short {
                    put(cache, sn, *size);
                }
            }
        }
        kept(&session, long, LONG).len()
    };
    let caches = declare();
    let filled = fill(&caches);
    let (long, short) = &caches;
    assert!(session.is_borrowing());
    let mut left = filled;
    for index in 0..PLACES {
        session.hold(index);
        let now = kept(&session, long, LONG);
        assert_eq!(now, newest(PUTS, now.len()), "its newest without a hole");
        // The place, and the rest of the block that goes for the last of it.
        assert!(
            left - now.len() <= HOLD_BACK_BYTES / LONG + 2,
            "{left} {now:?}"
        );
        left = now.len();
        for (cache, size) in short {
            assert_eq!(kept(&session, cache, *size), newest(100, 100), "{size}");
        }
    }
    assert!(!session.is_borrowing());
    assert!(session.free() < 2 * (LONG + 128), "{} free", session.free());
    put(long, PUTS, LONG);
    assert_eq!(kept(&session, long, LONG).last(), Some(&PUTS));
    for index in 0..PLACES {
        session.give(index);
    }
    // Short samples moved out lie between the long ones, each place's bytes short of one of those.
    let again = fill(&caches);
    assert!(
        again <= filled && filled - again <= 2 * (PLACES + 2),
        "{again} {filled}"
    );
    for index in (0..PLACES).rev() {
        session.hold(index);
        session.give(index);
    }
    let whole = Session::of(PLACES, 2 << 20).free();
    let retract = |(long, short): (CacheIn, [(CacheIn, usize); 3])| {
        long.retract();
        for (cache, _) in short {
            cache.retract();
        }
    };
    retract(caches);
    let caches = declare();
    let anew = fill(&caches);
    assert!(anew >= filled, "no fewer than before: {anew} {filled}");
    retract(caches);
    for index in 0..PLACES {
        session.hold(index);
    }
    assert_eq!(session.free(), whole, "every block comes back");
}

/// A put admitted to a block in a place a subscriber then takes keeps its sample all the same, or
/// withdraws it, though another put was admitted to the same block since. Turned red by a subscriber
/// that waits for a put or is refused for it, a sample written over the subscriber's bytes, or a block
/// lost.
#[test]
fn a_put_under_way_keeps_its_room_as_its_place_is_taken() {
    const SIZE: usize = 4_000;
    let session = Session::of(1, 64 * 1024);
    let (cache, other) = (session.declare(100), session.declare(100));
    let whole = session.free();
    let mut sn = 0;
    let mut under_way = Vec::new();
    for round in 0..3 {
        while !session.is_borrowing() {
            put(&cache, sn, SIZE);
            sn += 1;
        }
        let first = admit(&cache, 1_000 + round, SIZE);
        let second = admit(&other, 0, SIZE);
        let third = admit(&other, 0, 90);
        session.hold(0);
        let moved = session
            .memory
            .get()
            .with_table(|table| records::puts_moved(table));
        assert!(moved >= Some(round + 2), "CONTROL: {moved:?}");
        if round != 1 {
            other.withdraw(second);
        } else {
            keep_in(&other, second, round, SIZE);
        }
        under_way.push((first, third));
        session.give(0);
    }
    for (round, (first, third)) in under_way.into_iter().enumerate() {
        keep_in(&cache, first, 1_000 + round as u32, SIZE);
        other.withdraw(third);
    }
    let moved = session
        .memory
        .get()
        .with_table(|table| records::puts_moved(table));
    assert_eq!(moved, Some(0));
    let numbers = kept(&session, &cache, SIZE);
    assert_eq!(numbers[numbers.len() - 3..], [1_000, 1_001, 1_002]);
    assert_eq!(kept(&session, &other, SIZE), [1]);
    session.hold(0);
    cache.retract();
    other.retract();
    assert_eq!(session.free(), whole + 2 * QUEUE);
}

/// A publisher declared while another's samples fill every byte has its cache's queue where no
/// subscriber's place is, for a sample at most, and keeps its share once each is taken. Turned red by a
/// queue laid in a place borrowed, or a cache that goes with it.
#[test]
fn a_cache_declared_in_a_full_session_outlives_every_place_borrowed() {
    const SIZE: usize = 1_000;
    let session = Session::of(2, 64 * 1024);
    let first = session.declare(10_000);
    let puts = 3 * (HOLD_BACK_BYTES / SIZE) as u32;
    for sn in 0..puts {
        put(&first, sn, SIZE);
    }
    let before = kept(&session, &first, SIZE).len();
    let later: [CacheIn; 3] = core::array::from_fn(|_| session.declare(10));
    let after = kept(&session, &first, SIZE).len();
    assert!(before - after <= later.len(), "{before} {after}");
    session.hold(0);
    session.hold(1);
    for sn in 0..10 {
        for cache in &later {
            put(cache, sn, SIZE);
        }
    }
    for cache in &later {
        assert_eq!(kept(&session, cache, SIZE), newest(10, 10));
    }
}

/// What each cache says it keeps is what its samples' blocks are, whatever was done: puts of any length
/// kept, withdrawn and refused, those longer than a place among them, caches declared and retracted,
/// samples moved together, and places taken and given back under puts under way. Turned red by a path
/// that takes a sample off a cache or moves it and leaves the cache's count, or its last sample, as it
/// was, or by a subscriber refused.
#[test]
fn what_a_cache_says_it_keeps_is_what_its_samples_take() {
    const PLACES: usize = 5;
    const STEPS: u32 = if cfg!(miri) { 300 } else { 12_000 };
    const LONG: usize = HOLD_BACK_BYTES + HOLD_BACK_BYTES / 20;
    let session = Session::of(PLACES, 64 * 1024);
    let mut caches = vec![(session.declare(40), 0u32)];
    let mut under_way: Vec<(usize, CacheRoom, usize)> = Vec::new();
    let mut held = [false; PLACES];
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % below
    };
    let (mut borrowed, mut moved, mut across) = (0, 0, 0);
    for _ in 0..STEPS {
        match next(40) {
            0 if caches.len() < 6 => {
                let depth = [3, 40, 100_000][next(3)];
                caches.push((session.declare(depth), 0));
            }
            1 if caches.len() > 1 && under_way.is_empty() => {
                caches.swap_remove(next(caches.len())).0.retract();
            }
            2..=4 => {
                let index = next(PLACES);
                if held[index] {
                    session.give(index);
                } else {
                    session.hold(index);
                    let puts = session
                        .memory
                        .get()
                        .with_table(|table| records::puts_moved(table));
                    moved += puts.unwrap_or(0);
                }
                held[index] = !held[index];
            }
            5..=8 if under_way.len() < 4 => {
                let cache = next(caches.len());
                let size = [1, 90, 2_000, 9_000, LONG][next(5)];
                let bytes = payload(0, size);
                let body = numbered_body(&bytes);
                if let Ok(room) = caches[cache].0.check_room(&body) {
                    under_way.push((cache, room, size));
                }
            }
            9..=13 if !under_way.is_empty() => {
                let (cache, room, size) = under_way.swap_remove(next(under_way.len()));
                let (cache, sn) = &mut caches[cache];
                if next(2) == 0 {
                    cache.withdraw(room);
                } else {
                    keep_in(cache, room, *sn, size);
                    *sn += 1;
                }
            }
            _ => {
                let index = next(caches.len());
                let sizes = [1, 40, 90, 700, 2_000, 9_000, 70_000, LONG, 2 * LONG];
                let size = sizes[next(sizes.len())];
                let (cache, sn) = &mut caches[index];
                put(cache, *sn, size);
                *sn += 1;
            }
        }
        borrowed += u32::from(session.is_borrowing());
        session.memory.get().with_table(|table| {
            records::recount(table);
            table.each_block(&mut |_, len, free| across += u32::from(!free && len > LONG));
        });
    }
    assert!(
        borrowed > STEPS / 4 && (cfg!(miri) || moved > 20 && across > STEPS / 4),
        "CONTROL: {borrowed} {moved} {across}"
    );
}

/// Caches put into from several threads while subscribers come and go keep their newest without a hole,
/// and each subscriber's bytes are its own while it is there, whatever order the threads take the
/// memory's lock in. The CONTROL is that the caches borrow the subscribers' places before they come.
/// Turned red by a sample moved, or a place joined, between two takes of the memory's lock.
#[test]
#[cfg_attr(
    miri,
    ignore = "thousands of schedules; the other tests read the same bodies"
)]
fn subscribers_come_and_go_while_several_threads_put() {
    use wz_host_sync::model::{check, scope};
    /// The samples each cache is put, all but the last before the threads run.
    const PUTS: u32 = 24;
    check(|| {
        let session = Session::of(1, 32 * 1024);
        let caches = [4_000, 60].map(|size| (session.declare(PUTS as usize), size));
        for (cache, size) in &caches {
            (0..PUTS - 1).for_each(|sn| put(cache, sn, *size));
        }
        assert!(session.is_borrowing(), "CONTROL");
        scope(|threads| {
            for (cache, size) in &caches {
                threads.spawn(move || put(cache, PUTS - 1, *size));
            }
            session.hold(0);
            session.give(0);
        });
        for (cache, size) in &caches {
            let kept = kept(&session, cache, *size);
            assert_eq!(kept, newest(PUTS, kept.len()), "{size}");
            assert!(!kept.is_empty());
        }
    });
}
