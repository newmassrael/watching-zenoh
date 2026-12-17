// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The advanced subscriber's ordering machine hands on a sample it does not keep without
//! allocating: the in-order samples of a sequenced source and the newer samples of a timestamped
//! one, once the source is known. A sample is looked up by its source's fixed identity and handed
//! on as the view it was lent, so nothing of it is copied. The count is the measuring thread's
//! (a counting global allocator), so libtest's own threads move no number. A sample the machine
//! keeps past the call is copied into bytes the machine took before any sample came, so holding it
//! allocates nothing either: its control reads where the sample handed on later lies, and a second
//! control shows the window counts what its thread allocates.
#![cfg(all(
    feature = "advanced-recovery",
    any(feature = "callback-outlet", not(feature = "engine-host"))
))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_ext_pubsub::advanced_subscriber::{Delivery, MissHandlers, State};
use wz_session_core::sample::{Sample, SourceInfo, TimestampHint};

/// Counts the allocations made BY THE CURRENT THREAD.
struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call forwards to `System` unchanged; the only addition is a
// bump of a thread-local cell without a destructor, which neither allocates
// nor unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn allocations() -> usize {
    ALLOCATIONS.with(Cell::get)
}

/// A machine that counts what it hands on into `heard`; `retransmission` says whether a forward
/// gap is buffered.
fn machine(retransmission: bool, heard: &Arc<AtomicUsize>) -> State {
    let heard = Arc::clone(heard);
    State::new(
        Box::new(move |_delivery: Delivery<'_>| {
            heard.fetch_add(1, Ordering::SeqCst);
        }),
        MissHandlers::default(),
    )
    .with_retransmission(retransmission)
}

/// What a recording machine handed on, in order: each sample's first payload byte and the
/// address its payload was read at.
type Heard = Arc<Mutex<Vec<(Option<u8>, usize)>>>;

/// A machine that buffers forward gaps and records what it hands on into `heard`.
fn recording_machine(heard: &Heard) -> State {
    let heard = Arc::clone(heard);
    State::new(
        Box::new(move |delivery: Delivery<'_>| {
            let heard_now = delivery.with_view(|view| {
                (
                    view.payload
                        .flat()
                        .and_then(|payload| payload.first().copied()),
                    view.payload
                        .flat()
                        .map_or(0, |payload| payload.as_ptr() as usize),
                )
            });
            heard
                .lock()
                .expect("the record is not poisoned")
                .push(heard_now);
        }),
        MissHandlers::default(),
    )
    .with_retransmission(true)
}

/// A put carrying `SourceInfo(zid 0x02, eid 7, sn)`.
fn sequenced(sn: u32) -> Sample {
    sequenced_carrying(sn, 0xA0)
}

/// A put carrying `SourceInfo(zid 0x02, eid 7, sn)` and the one payload byte `byte`.
fn sequenced_carrying(sn: u32, byte: u8) -> Sample {
    let mut sample = Sample::new_put("demo/data", vec![byte]);
    sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
    sample
}

/// A put carrying a timestamp of the id `0x03` and no source info.
fn timestamped(time: u64) -> Sample {
    let mut sample = Sample::new_put("demo/data", vec![0xB0]);
    sample.timestamp = Some(TimestampHint::new(time, &[0x03]).expect("a one-byte id"));
    sample
}

#[test]
fn in_order_samples_of_a_known_sequenced_source_allocate_nothing() {
    let heard = Arc::new(AtomicUsize::new(0));
    let mut state = machine(false, &heard);
    let samples: Vec<Sample> = (0..9).map(sequenced).collect();
    // The first sample meets the source, which takes its row in the table.
    assert!(state.handle_live(&samples[0].record(), 1).is_none());
    let before = allocations();
    for sample in &samples[1..] {
        assert!(state.handle_live(&sample.record(), 1).is_none());
    }
    let during = allocations() - before;
    assert_eq!(heard.load(Ordering::SeqCst), 9, "every sample is handed on");
    assert_eq!(
        during, 0,
        "an in-order sample of a known source allocates nothing"
    );
}

#[test]
fn newer_samples_of_a_known_timestamped_source_allocate_nothing() {
    let heard = Arc::new(AtomicUsize::new(0));
    let mut state = machine(false, &heard);
    let samples: Vec<Sample> = (1..=9).map(timestamped).collect();
    assert!(state.handle_live(&samples[0].record(), 1).is_none());
    let before = allocations();
    for sample in &samples[1..] {
        assert!(state.handle_live(&sample.record(), 1).is_none());
    }
    let during = allocations() - before;
    assert_eq!(
        heard.load(Ordering::SeqCst),
        9,
        "every newer sample is handed on"
    );
    assert_eq!(
        during, 0,
        "a newer sample of a known source allocates nothing"
    );
}

/// CONTROL: a sample the machine must keep past the call is copied, into the ring the machine
/// holds in its own bytes, so holding it allocates nothing. Once the gap is filled the held sample
/// is handed on from those bytes and not from the caller's sample, while a sample handed on at once
/// is read where the caller's lies: a machine that kept the caller's sample by its address would
/// hand the held one on from the caller's bytes.
#[test]
fn a_sample_the_machine_buffers_is_copied_into_its_own_bytes() {
    let heard: Heard = Arc::new(Mutex::new(Vec::with_capacity(4)));
    let mut state = recording_machine(&heard);
    let (first, filler, after_gap) = (
        sequenced(0),
        sequenced_carrying(1, 0xA1),
        sequenced_carrying(2, 0xA2),
    );
    assert!(state.handle_live(&first.record(), 1).is_none());
    let before = allocations();
    let request = state.handle_live(&after_gap.record(), 1);
    let during = allocations() - before;
    assert!(request.is_some(), "the gap asks for recovery");
    assert_eq!(
        heard.lock().expect("the record is not poisoned").len(),
        1,
        "the sample past the gap is held"
    );
    assert_eq!(
        during, 0,
        "the held copy lies in bytes the machine took before the window"
    );
    assert!(
        state.handle_live(&filler.record(), 1).is_none(),
        "the get in flight is not asked again"
    );
    let record = heard.lock().expect("the record is not poisoned");
    let bytes: Vec<Option<u8>> = record.iter().map(|(byte, _)| *byte).collect();
    assert_eq!(
        bytes,
        [Some(0xA0), Some(0xA1), Some(0xA2)],
        "the filled gap lets the held sample go on after it"
    );
    let (filled_at, held_at) = (record[1].1, record[2].1);
    assert_eq!(
        filled_at,
        filler.payload.as_ptr() as usize,
        "a sample handed on at once is read in the caller's bytes"
    );
    assert_ne!(
        held_at,
        after_gap.payload.as_ptr() as usize,
        "the held sample is not read in the caller's bytes"
    );
    assert!(
        state.holds_at(held_at),
        "the held sample is read in the machine's own bytes"
    );
}

/// CONTROL: the window counts what its own thread allocates, so a count of nothing above is the
/// machine's and not a window that sees nothing.
#[test]
fn the_window_counts_what_its_thread_allocates() {
    let before = allocations();
    let kept = std::hint::black_box(Vec::<u8>::with_capacity(16));
    let during = allocations() - before;
    drop(kept);
    assert!(during > 0, "the window sees an allocation of its thread");
}
