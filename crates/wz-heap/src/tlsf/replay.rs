// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The measurement of replacement PA's first step (`docs/size/steps/payload-arena.md` 5.1): the
//! allocation patterns of zenoh-pico's own test programs replayed, the same on every machine,
//! through each shape of TLSF the design weighs and through a binary buddy, the baseline. For each
//! pattern and allocator: the span the pattern needs with no refusal (bisected) against its peak
//! of live bytes, the refusals in the default payload memory and how many of them came with the
//! bytes free, the worst external fragmentation there, the worst take and give in list and bitmap
//! steps and in nanoseconds, and the allocator's own bytes. Printed as one table; read with
//! `--nocapture`, the times with `--release`.

use super::tests::{span, Draw};
use super::*;
use std::boxed::Box;
use std::time::Instant;
use std::vec::Vec;

/// A block's head: the payload's and the receive cell's (`wz-capi-pico`'s `BlockHead`).
const HEAD: usize = 16;

/// The payload memory of a build of the default limits.
const DEFAULT_SPAN: usize = 137_024;

/// The key of the multi-publisher test's samples, laid in each kept sample's block.
const MULTI_KEY: usize = "zenoh-pico/multi-pubsub".len();

#[derive(Clone, Copy)]
enum Op {
    Take { id: usize, bytes: usize },
    Give { id: usize },
}

struct Pattern {
    name: &'static str,
    ops: Vec<Op>,
    ids: usize,
}

#[derive(Default)]
struct Ops {
    ops: Vec<Op>,
    ids: usize,
}

impl Ops {
    fn take(&mut self, bytes: usize) -> usize {
        let id = self.ids;
        self.ids += 1;
        self.ops.push(Op::Take { id, bytes });
        id
    }

    fn give(&mut self, id: usize) {
        self.ops.push(Op::Give { id });
    }

    fn done(self, name: &'static str) -> Pattern {
        Pattern {
            name,
            ops: self.ops,
            ids: self.ids,
        }
    }
}

/// `vendor/zenoh-pico/tests/z_client_test.c` @ `#define MSG_LEN 1024`: MSG (1,000) puts of
/// MSG_LEN bytes and FRAGMENT_MSG_NB (100) of FRAGMENT_MSG_LEN (100,000), each payload copied,
/// put and let go, and a reply's text (`demo/example/%u`) for each of QRY (100) queries.
fn client() -> Pattern {
    let mut ops = Ops::default();
    for put in 0..1000u32 {
        let payload = ops.take(HEAD + 1024);
        ops.give(payload);
        if put.is_multiple_of(10) {
            let reply = ops.take(HEAD + "demo/example/99".len());
            ops.give(reply);
        }
    }
    for _ in 0..100 {
        let payload = ops.take(HEAD + 100_000);
        ops.give(payload);
    }
    ops.done("client")
}

/// `vendor/zenoh-pico/tests/z_multi_pubsub_test.c` @ `test_multi_pub_multi_sub(10, 10);`: ten
/// publishers put NUM_MSGS (8) texts `m=%d p=%d` each, every one of ten subscribers keeps each
/// sample in its channel (the key and the payload laid in one block) until all are put, then each
/// channel is drained, each sample's payload read as a string and the sample let go.
fn multi() -> Pattern {
    let text = "m=0 p=0".len();
    let mut ops = Ops::default();
    let mut kept: Vec<Vec<usize>> = (0..10).map(|_| Vec::new()).collect();
    for _ in 0..8 {
        for _ in 0..10 {
            let payload = ops.take(HEAD + text);
            for channel in &mut kept {
                channel.push(ops.take(HEAD + MULTI_KEY + text));
            }
            ops.give(payload);
        }
    }
    for channel in kept {
        for sample in channel {
            let string = ops.take(HEAD + text + 1);
            ops.give(string);
            ops.give(sample);
        }
    }
    ops.done("multi")
}

/// `vendor/zenoh-pico/tests/z_perf_tx.c` @ `unsigned long len_array[] = {1048576, 524288, 262144, 131072, 65536, 32768, 16384, 8192, 4096,`:
/// the sizes of its sweep, largest first, each copied twenty times with two in flight (the test
/// hands its buffer over without a copy; a program that copies is the case the arena serves).
fn sweep() -> Pattern {
    let mut ops = Ops::default();
    for shift in (3..=20).rev() {
        let mut flight: Vec<usize> = Vec::new();
        for _ in 0..20 {
            flight.push(ops.take(HEAD + (1 << shift)));
            if flight.len() == 2 {
                ops.give(flight.remove(0));
            }
        }
        for id in flight {
            ops.give(id);
        }
    }
    ops.done("sweep")
}

/// A ring channel of sixteen samples kept from a publisher of payloads drawn log-uniformly from 8
/// to 8,191 bytes, each payload copied, put and let go, the oldest sample let go for the newest:
/// synthetic, the sizes within the default largest message, the depth of
/// `vendor/zenoh-pico/tests/z_api_advanced_pubsub_test.c` @ `ASSERT_OK(z_fifo_channel_sample_new(&closure, &handler, 10));`
/// rounded up.
fn ring() -> Pattern {
    let mut ops = Ops::default();
    let mut draw = Draw(0x5eed);
    let mut kept: Vec<usize> = Vec::new();
    for _ in 0..5000 {
        let base = 8usize << draw.below(10);
        let bytes = base + draw.below(base as u64) as usize;
        let payload = ops.take(HEAD + bytes);
        kept.push(ops.take(HEAD + MULTI_KEY + bytes));
        ops.give(payload);
        if kept.len() > 16 {
            ops.give(kept.remove(0));
        }
    }
    for id in kept {
        ops.give(id);
    }
    ops.done("ring")
}

/// The fragmenting order: small and medium blocks laid alternately, the medium ones let go, then
/// blocks of twice a medium asked: synthetic, the shape of a worst case for any allocator that
/// does not move what it handed out (J. M. Robson, J. ACM 21(3), 1974).
fn adversary() -> Pattern {
    let mut ops = Ops::default();
    let (mut small, mut medium) = (Vec::new(), Vec::new());
    let mut asked = 0;
    while asked < 120_000 {
        small.push(ops.take(HEAD + 16));
        medium.push(ops.take(HEAD + 1024));
        asked += 2 * HEAD + 16 + 1024;
    }
    let count = medium.len();
    for id in medium {
        ops.give(id);
    }
    let large: Vec<usize> = (0..count / 2).map(|_| ops.take(HEAD + 2048)).collect();
    for id in large.into_iter().chain(small) {
        ops.give(id);
    }
    ops.done("adversary")
}

/// One allocator over one span, read as offsets of its area.
trait Arena {
    fn take(&mut self, bytes: usize) -> Option<(usize, usize)>;
    fn give(&mut self, at: usize);
    fn free_bytes(&self) -> usize;
    fn largest_free(&mut self) -> usize;
    fn control(&self) -> usize;
    fn steps(&self) -> u64;
    /// Whether a refusal of `bytes` holds: TLSF's is exact, so no free block holds them.
    fn refusal_holds(&self, _bytes: usize) -> bool {
        true
    }
}

struct TlsfArena<const SLI: u32, const SHIFT: u32> {
    _memory: Vec<u128>,
    // A place handed back is made from this pointer, which carries the span's provenance: one made
    // from an address alone points into nothing.
    base: NonNull<u8>,
    tlsf: Tlsf<SLI, SHIFT>,
    control: usize,
}

impl<const SLI: u32, const SHIFT: u32> TlsfArena<SLI, SHIFT> {
    fn new(bytes: usize) -> Option<Self> {
        let (memory, at) = span(bytes);
        // SAFETY: the span lies in `memory`, which the arena keeps alive as long as itself.
        let tlsf = unsafe { Tlsf::<SLI, SHIFT>::new(at, bytes) }?;
        Some(Self {
            _memory: memory,
            base: at,
            tlsf,
            control: Tlsf::<SLI, SHIFT>::control_bytes(bytes),
        })
    }
}

impl<const SLI: u32, const SHIFT: u32> Arena for TlsfArena<SLI, SHIFT> {
    fn take(&mut self, bytes: usize) -> Option<(usize, usize)> {
        let (place, granted) = self.tlsf.take(bytes)?;
        Some((place.as_ptr() as usize - self.tlsf.area_start(), granted))
    }

    fn give(&mut self, at: usize) {
        let place = core::num::NonZeroUsize::new(self.tlsf.area_start() + at)
            .map(|address| self.base.with_addr(address))
            .expect("a place");
        // SAFETY: a block this arena handed out, given once.
        assert!(unsafe { self.tlsf.give(place) }.is_some());
    }

    fn free_bytes(&self) -> usize {
        self.tlsf.free_bytes()
    }

    fn largest_free(&mut self) -> usize {
        self.tlsf.largest_free()
    }

    fn control(&self) -> usize {
        self.control
    }

    fn steps(&self) -> u64 {
        self.tlsf.steps
    }

    fn refusal_holds(&self, bytes: usize) -> bool {
        let need = bytes.div_ceil(GRANULE).max(LEAST as usize) * GRANULE;
        let mut holds = true;
        self.tlsf.each_free(|_, free| holds &= free < need);
        holds
    }
}

/// A binary buddy system (K. C. Knowlton, 1965; Knuth 2.5) over the same span: blocks of a power
/// of two granules, its in-band head the size word TLSF's has, free lists by order with a bitmap,
/// the span cut into blocks of the powers of two its granules sum to.
struct Buddy {
    _memory: Vec<u128>,
    area: *mut u8,
    tops: Vec<(u32, u32)>,
    heads: [u32; 32],
    bitmap: u32,
    free: usize,
    steps: u64,
    control: usize,
}

impl Buddy {
    fn new(bytes: usize) -> Option<Self> {
        let granules = u32::try_from(bytes / GRANULE).ok()?;
        let tops_most = granules.count_ones() as usize;
        let control = (32 * 4 + 4 + tops_most * 8).div_ceil(GRANULE) * GRANULE;
        let (mut memory, _) = span(bytes);
        // SAFETY: the control's bytes lie at the start of the buffer, which holds `bytes`.
        let area = unsafe { memory.as_mut_ptr().cast::<u8>().add(control) };
        let mut buddy = Self {
            _memory: memory,
            area,
            tops: Vec::new(),
            heads: [NONE; 32],
            bitmap: 0,
            free: 0,
            steps: 0,
            control,
        };
        let mut left = (bytes - control) / GRANULE;
        let mut start = 0u32;
        for order in (1..32u32).rev() {
            if left >= 1 << order {
                buddy.tops.push((start, order));
                buddy.mark(start, order, true);
                buddy.insert(start, order);
                start += 1 << order;
                left -= 1 << order;
            }
        }
        Some(buddy)
    }

    fn word(&self, block: u32) -> *mut usize {
        self.area
            .wrapping_add(block as usize * GRANULE + SIZE_WORD_AT)
            .cast()
    }

    fn links(&self, block: u32) -> *mut u32 {
        self.area
            .wrapping_add(block as usize * GRANULE + GRANULE)
            .cast()
    }

    fn mark(&mut self, block: u32, order: u32, free: bool) {
        let bytes = (1usize << order) * GRANULE;
        // SAFETY: a block's head, in the buffer.
        unsafe {
            self.word(block)
                .write(if free { bytes | FREE } else { bytes })
        };
    }

    fn insert(&mut self, block: u32, order: u32) {
        self.steps += 1;
        let next = self.heads[order as usize];
        // SAFETY: a free block's links, in the buffer.
        unsafe {
            self.links(block).write(next);
            self.links(block).add(1).write(NONE);
            if next != NONE {
                self.links(next).add(1).write(block);
            }
        }
        self.heads[order as usize] = block;
        self.bitmap |= 1 << order;
        self.free += (1usize << order) * GRANULE;
    }

    fn remove(&mut self, block: u32, order: u32) {
        self.steps += 1;
        // SAFETY: as above.
        unsafe {
            let next = self.links(block).read();
            let previous = self.links(block).add(1).read();
            if previous == NONE {
                self.heads[order as usize] = next;
            } else {
                self.links(previous).write(next);
            }
            if next != NONE {
                self.links(next).add(1).write(previous);
            }
        }
        if self.heads[order as usize] == NONE {
            self.bitmap &= !(1 << order);
        }
        self.free -= (1usize << order) * GRANULE;
    }
}

impl Arena for Buddy {
    fn take(&mut self, bytes: usize) -> Option<(usize, usize)> {
        let granules = u32::try_from(bytes.div_ceil(GRANULE)).ok()?.max(LEAST);
        let order = 32 - (granules - 1).leading_zeros();
        if order >= 32 {
            return None;
        }
        self.steps += 1;
        let above = self.bitmap & (u32::MAX << order);
        if above == 0 {
            return None;
        }
        let mut at = above.trailing_zeros();
        let block = self.heads[at as usize];
        self.remove(block, at);
        while at > order {
            at -= 1;
            let half = block + (1 << at);
            self.mark(half, at, true);
            self.insert(half, at);
        }
        self.mark(block, order, false);
        Some((block as usize * GRANULE, (1usize << order) * GRANULE))
    }

    fn give(&mut self, at: usize) {
        let mut block = (at / GRANULE) as u32;
        // SAFETY: a held block's head.
        let bytes = unsafe { self.word(block).read() } & SIZE_MASK;
        let mut order = (bytes / GRANULE).trailing_zeros();
        loop {
            self.steps += 1;
            let &(top, top_order) = self
                .tops
                .iter()
                .find(|&&(top, order)| block >= top && block < top + (1 << order))
                .expect("a block of the area");
            if order == top_order {
                break;
            }
            let buddy = top + ((block - top) ^ (1 << order));
            // SAFETY: a buddy is a block's start, its head written.
            let word = unsafe { self.word(buddy).read() };
            if word & FREE == 0 || (word & SIZE_MASK) != (1usize << order) * GRANULE {
                break;
            }
            self.remove(buddy, order);
            block = block.min(buddy);
            order += 1;
        }
        self.mark(block, order, true);
        self.insert(block, order);
    }

    fn free_bytes(&self) -> usize {
        self.free
    }

    fn largest_free(&mut self) -> usize {
        if self.bitmap == 0 {
            0
        } else {
            (1usize << (31 - self.bitmap.leading_zeros())) * GRANULE
        }
    }

    fn control(&self) -> usize {
        self.control
    }

    fn steps(&self) -> u64 {
        self.steps
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shape {
    Tlsf(u32, u32),
    Buddy,
}

impl Shape {
    const ALL: [Shape; 7] = [
        Shape::Tlsf(2, 0),
        Shape::Tlsf(2, 1),
        Shape::Tlsf(2, 2),
        Shape::Tlsf(3, 0),
        Shape::Tlsf(3, 1),
        Shape::Tlsf(3, 2),
        Shape::Buddy,
    ];

    fn over(self, bytes: usize) -> Option<Box<dyn Arena>> {
        fn boxed<A: Arena + 'static>(arena: Option<A>) -> Option<Box<dyn Arena>> {
            arena.map(|arena| Box::new(arena) as Box<dyn Arena>)
        }
        match self {
            Shape::Tlsf(2, 0) => boxed(TlsfArena::<2, 0>::new(bytes)),
            Shape::Tlsf(2, 1) => boxed(TlsfArena::<2, 1>::new(bytes)),
            Shape::Tlsf(2, 2) => boxed(TlsfArena::<2, 2>::new(bytes)),
            Shape::Tlsf(3, 0) => boxed(TlsfArena::<3, 0>::new(bytes)),
            Shape::Tlsf(3, 1) => boxed(TlsfArena::<3, 1>::new(bytes)),
            Shape::Tlsf(3, 2) => boxed(TlsfArena::<3, 2>::new(bytes)),
            Shape::Tlsf(..) => None,
            Shape::Buddy => boxed(Buddy::new(bytes)),
        }
    }

    fn label(self) -> std::string::String {
        match self {
            Shape::Tlsf(sli, shift) => {
                std::format!("TLSF SLI {sli}, linear {} B", (16 << shift) << sli)
            }
            Shape::Buddy => "buddy".into(),
        }
    }
}

#[derive(Default, PartialEq, Eq, Debug)]
struct Run {
    peak_asked: usize,
    peak_granted: usize,
    refused: usize,
    refused_with_bytes: usize,
    worst_fragmentation: usize,
    take_steps: u64,
    give_steps: u64,
}

#[derive(Default)]
struct Times {
    take_ns: u128,
    give_ns: u128,
}

fn run(arena: &mut dyn Arena, pattern: &Pattern, fragmentation: bool) -> (Run, Times) {
    let mut held: Vec<Option<(usize, usize, usize)>> = std::vec![None; pattern.ids];
    let (mut run, mut times) = (Run::default(), Times::default());
    let (mut asked_now, mut granted_now) = (0, 0);
    for op in &pattern.ops {
        let steps = arena.steps();
        let clock = Instant::now();
        match *op {
            Op::Take { id, bytes } => {
                let taken = arena.take(bytes);
                times.take_ns = times.take_ns.max(clock.elapsed().as_nanos());
                run.take_steps = run.take_steps.max(arena.steps() - steps);
                match taken {
                    Some((at, granted)) => {
                        held[id] = Some((at, granted, bytes));
                        asked_now += bytes;
                        granted_now += granted;
                        run.peak_asked = run.peak_asked.max(asked_now);
                        run.peak_granted = run.peak_granted.max(granted_now);
                    }
                    None => {
                        run.refused += 1;
                        if arena.free_bytes() >= bytes {
                            run.refused_with_bytes += 1;
                        }
                        assert!(
                            arena.refusal_holds(bytes),
                            "{} refused with a block that holds it",
                            pattern.name
                        );
                    }
                }
                if fragmentation && arena.free_bytes() > 0 {
                    let free = arena.free_bytes();
                    let largest = arena.largest_free();
                    run.worst_fragmentation =
                        run.worst_fragmentation.max(1000 - largest * 1000 / free);
                }
            }
            Op::Give { id } => {
                if let Some((at, granted, bytes)) = held[id].take() {
                    arena.give(at);
                    times.give_ns = times.give_ns.max(clock.elapsed().as_nanos());
                    run.give_steps = run.give_steps.max(arena.steps() - steps);
                    asked_now -= bytes;
                    granted_now -= granted;
                }
            }
        }
    }
    assert_eq!(
        (asked_now, granted_now),
        (0, 0),
        "{}: every block given back",
        pattern.name
    );
    (run, times)
}

/// The least span (to a granule, bisected) the pattern runs in with no refusal.
fn needed(shape: Shape, pattern: &Pattern, peak: usize) -> usize {
    let fits = |bytes: usize| {
        shape
            .over(bytes)
            .is_some_and(|mut arena| run(&mut *arena, pattern, false).0.refused == 0)
    };
    let mut high = (2 * peak).max(4096).next_multiple_of(GRANULE);
    while !fits(high) {
        high *= 2;
    }
    let mut low = peak.next_multiple_of(GRANULE);
    while high - low > GRANULE {
        let middle = ((low + high) / 2).next_multiple_of(GRANULE);
        if fits(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// The table of the measurement. Its assertions hold the replay itself: every block given back,
/// a TLSF refusal exact, a run the same twice. The figures are read, not judged.
#[test]
fn replay_the_programs_patterns_through_each_shape() {
    // The interpreter replays the smallest pattern: what it reads is each shape's bodies, which
    // every pattern runs; the table is the native run's.
    let patterns = if cfg!(miri) {
        std::vec![multi()]
    } else {
        std::vec![client(), multi(), sweep(), ring(), adversary()]
    };
    std::println!(
        "| pattern | allocator | control B | peak live B | span needed B | needed / peak | refused in {DEFAULT_SPAN} B (of them with the bytes free) | worst ext. frag. per mille | rounding at peak B | worst take steps | worst give steps | worst take ns | worst give ns |"
    );
    std::println!("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for pattern in &patterns {
        for shape in Shape::ALL {
            let mut roomy = shape.over(1 << 24).expect("an allocator");
            let (whole, _) = run(&mut *roomy, pattern, false);
            assert_eq!(whole.refused, 0, "{}: refused in 16 MiB", pattern.name);
            let need = needed(shape, pattern, whole.peak_asked);
            let mut arena = shape.over(DEFAULT_SPAN).expect("an allocator");
            let control = arena.control();
            let (default, times) = run(&mut *arena, pattern, true);
            let mut again = shape.over(DEFAULT_SPAN).expect("an allocator");
            assert_eq!(
                run(&mut *again, pattern, true).0,
                default,
                "a run is the same twice"
            );
            std::println!(
                "| {} | {} | {} | {} | {} | {}.{:03} | {} ({}) | {} | {} | {} | {} | {} | {} |",
                pattern.name,
                shape.label(),
                control,
                whole.peak_asked,
                need,
                need / whole.peak_asked,
                need % whole.peak_asked * 1000 / whole.peak_asked,
                default.refused,
                default.refused_with_bytes,
                default.worst_fragmentation,
                whole.peak_granted - whole.peak_asked,
                default.take_steps.max(whole.take_steps),
                default.give_steps.max(whole.give_steps),
                times.take_ns,
                times.give_ns,
            );
        }
    }
}
