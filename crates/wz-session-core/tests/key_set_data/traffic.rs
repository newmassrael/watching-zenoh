// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The traffic `tests/key_set_cost.rs` counts and `benches/key_set_cost.rs` times: the fixture's
//! subscribers on an open table or a closed one, a sample of every key, and what a thread asks the
//! heap for meanwhile. Each includes this file, since both need the allocator to be the process's.
//!
//! * `rotate`: the messages cycle through every key of the fixture (18 keys, 8 subscribers, several
//!   of them wildcards). On an open table this is mostly the match memory's misses, since the memory
//!   holds a few keys at a time; it is what a node that hears many keys sees.
//! * `repeat`: one key, again and again. On an open table the memory answers every message after the
//!   first; it is what a node that hears one stream sees, and the case the memory was built for.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;

use super::fixture::key_set::{CATALOGUE, DECLARED};
use wz_session_core::key_catalogue::{EntityKind, KeyId};
use wz_session_core::key_gate::KeyGate;
use wz_session_core::locality::Locality;
use wz_session_core::pubsub::SubscriberTable;
use wz_session_core::sample::Sample;
use wz_session_core::sink::{SampleRef, SampleSink};

/// The system allocator, counting what this thread asks it for.
struct Counting;

std::thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

pub fn allocations_here() -> usize {
    ALLOCATIONS.with(Cell::get)
}

pub fn count_one() {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
}

// SAFETY: every method defers to `System` with the arguments it was given; the counter is a
// per-thread cell that is never allocated through.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_one();
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_one();
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count_one();
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// A sink that counts its deliveries and does nothing else.
pub struct Count(Rc<Cell<usize>>);

impl SampleSink for Count {
    fn deliver(&mut self, _sample: &SampleRef<'_>) {
        self.0.set(self.0.get() + 1);
    }
}

pub fn table(closed: bool, delivered: &Rc<Cell<usize>>) -> SubscriberTable<Count> {
    let mut table: SubscriberTable<Count> = SubscriberTable::with_sink_backing();
    if closed {
        table.set_key_gate(KeyGate::closed(&CATALOGUE));
    }
    for (kind, pattern) in DECLARED.iter() {
        if *kind == EntityKind::Subscriber {
            table
                .register_sink(pattern, Locality::Any, Count(Rc::clone(delivered)))
                .expect("room for the fixture's subscribers");
        }
    }
    table
}

pub fn samples() -> Vec<Sample> {
    (0..CATALOGUE.key_count())
        .map(|index| {
            let key = KeyId::new(index as u16);
            Sample::new_put(CATALOGUE.text(key), vec![0u8; 16])
        })
        .collect()
}

/// The two orders of the samples: every key in turn, and one key alone.
pub fn orders() -> [(&'static str, Vec<usize>); 2] {
    let one = CATALOGUE
        .find_exact("lab/sensor/temp")
        .expect("declared")
        .index();
    [
        ("rotate", (0..CATALOGUE.key_count()).collect()),
        ("repeat", vec![one]),
    ]
}

/// `messages` deliveries of the cycle `order` over `samples`.
pub fn run(
    table: &mut SubscriberTable<Count>,
    samples: &[Sample],
    order: &[usize],
    messages: usize,
) {
    for number in 0..messages {
        let sample = &samples[order[number % order.len()]];
        table.dispatch_borrowed(&sample.record(), true);
    }
}
