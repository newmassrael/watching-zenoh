// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! ARCHITECTURE section 9.3 on the AP reassembly, counted by the allocator and
//! read by address: under `runtime-zero-copy` a rejoined message's records are
//! read in the reassembly pool slot its fragments were staged into, so the
//! chain is never copied out of the slot, completing it costs no allocation
//! beyond the Router's own work and what reading the same batch from a frame
//! the link lent costs, and the slot is free for the next chain once the walk
//! of its records returns.
//!
//! The fragments are driven through the production receive,
//! `wz_session_core::drive::dispatch_datagram_reassembling`, over the
//! production Router type (`TokioReassembly`, the pooled arena under this
//! feature). Host-test level.
#![cfg(all(
    feature = "runtime-zero-copy",
    feature = "codec-push",
    feature = "transport-unicast"
))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use wz_codecs::msg_put::MsgPutExtensionsHas0x12;
use wz_codecs::push::PushViewVariant;
use wz_runtime_tokio::reassembly::TokioReassembly;
use wz_runtime_tokio::runtime_impl::{TokioRuntime, TokioTime};
use wz_runtime_tokio::session_glue::{new_session_actions, new_session_engine};
use wz_runtime_tokio_test_support::{established_session_actions, fixture_session_init_params};
use wz_session_core::drive::{dispatch_datagram, dispatch_datagram_reassembling, DatagramReader};
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
use wz_session_core::qos::Priority;
use wz_session_core::reassembly_dispatch::ReassemblyConfig;
use wz_session_core::reliability::Reliability;

/// Counts the allocations made BY THE CURRENT THREAD: everything a test drives
/// here runs on its own thread, so libtest's threads (which start, report and
/// join tests) cannot move a count the way a process-wide counter let them.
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

/// One test at a time in this binary, as it was when the counter was
/// process-wide; the counter is per thread now, so this no longer protects a
/// count.
static SERIAL: Mutex<()> = Mutex::new(());

/// Take [`SERIAL`]; a test that failed while holding it says nothing about the
/// next one, so a poisoned lock is taken all the same.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn allocations() -> usize {
    ALLOCATIONS.with(Cell::get)
}

type Actions = Arc<wz_session_core::session_actions::SessionLinkActions<TokioRuntime, TokioTime>>;
type Engine = wz_session_core::drive::SessionEngine<TokioRuntime, TokioTime>;

/// A link that records the frames it is handed, as bytes.
struct Recorder(Mutex<Vec<Vec<u8>>>);

impl BoxedLinkDriver for Recorder {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.0.lock().expect("frames").push(bytes.to_vec());
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close_blocking(&self) {}
}

const KEY: &str = "home/reassembled";
static PAYLOAD: [u8; 3000] = [0xA7; 3000];

/// The batch a whole Frame carries for one Put of [`PAYLOAD`], as the session's
/// own heap path encodes it: the frame after its header byte and `VLE(sn)`.
fn batch() -> Vec<u8> {
    let link = Arc::new(Recorder(Mutex::new(Vec::new())));
    let mut params = fixture_session_init_params();
    params.initial_sn = 7;
    params.batch_size = u16::MAX;
    let actions = established_session_actions(link.clone(), params);
    actions
        .send_push_literal(KEY, &PAYLOAD, true)
        .expect("the push is sent");
    let frames = link.0.lock().expect("frames");
    assert_eq!(frames.len(), 1, "one push is one frame");
    // Header byte, then `VLE(7)`, one byte.
    frames[0][2..].to_vec()
}

/// A reliable `Frame` header (`0x05 | R`).
const FRAME_R: u8 = 0x25;
/// A reliable `Fragment` header (`0x06 | R`), and its M bit: more follow.
const FRAGMENT_R: u8 = 0x26;
const FRAGMENT_M: u8 = 0x40;

/// The batch a whole Frame carries for one Put of [`PAYLOAD`], as the session's
/// own heap path encodes it: the frame after its header byte and `VLE(sn)`.
fn batch() -> Vec<u8> {
    let link = Arc::new(Recorder(Mutex::new(Vec::new())));
    let mut params = fixture_session_init_params();
    params.initial_sn = 7;
    params.batch_size = u16::MAX;
    let actions = established_session_actions(link.clone(), params);
    actions
        .send_push_literal(KEY, &PAYLOAD, true)
        .expect("the push is sent");
    let frames = link.0.lock().expect("frames");
    assert_eq!(frames.len(), 1, "one push is one frame");
    // Header byte, then `VLE(7)`, one byte.
    frames[0][2..].to_vec()
}

/// The batch cut into three reliable `Fragment` datagrams at SNs from `base_sn` on, each SN
/// under 128 so its VLE is one byte.
fn fragments(batch: &[u8], base_sn: u8) -> Vec<Vec<u8>> {
    let third = batch.len().div_ceil(3);
    batch
        .chunks(third)
        .enumerate()
        .map(|(i, chunk)| {
            let more = (i + 1) * third < batch.len();
            let header = if more {
                FRAGMENT_R | FRAGMENT_M
            } else {
                FRAGMENT_R
            };
            let mut unit = vec![header, base_sn + i as u8];
            unit.extend_from_slice(chunk);
            unit
        })
        .collect()
}

/// The batch as one reliable `Frame` datagram at `sn`, under 128.
fn frame(batch: &[u8], sn: u8) -> Vec<u8> {
    let mut unit = vec![FRAME_R, sn];
    unit.extend_from_slice(batch);
    unit
}

/// Where the inline payload of a lent Put lies, and whether it is the one sent; `None` for an
/// event that lends no Put.
fn lent_put(event: &IterationEvent<'_, '_>) -> Option<(usize, bool)> {
    let IterationEvent::InPlace(record) = event else {
        return None;
    };
    let (PushViewVariant::CodecZenohMsgPut(put) | PushViewVariant::Default { body: put, .. }) =
        &record.push()?.body
    else {
        return None;
    };
    let MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } = &put.extensions_has_0x12 else {
        panic!("a literal Put carries its payload inline");
    };
    let payload = payload.into_inner();
    Some((payload.as_ptr() as usize, payload == PAYLOAD.as_slice()))
}

fn session() -> (Actions, Engine) {
    let link = Arc::new(Recorder(Mutex::new(Vec::new())));
    let actions = new_session_actions(link, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    actions.fact_inbound_peer_zid(|slot| *slot = Some([0x0A; 4].into()));
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    (actions, engine)
}

struct Completion {
    /// Allocations made by the dispatch of the datagram that completed the chain.
    allocations: usize,
    /// Where the payload of the Put the walk lent lay.
    at: usize,
    /// The lent payload was the one sent.
    intact: bool,
}

/// Drive one chain's datagrams through the production receive and measure the dispatch of the
/// last one, which completes it.
fn complete_one_chain(
    reasm: &mut TokioReassembly,
    actions: &Actions,
    engine: &mut Engine,
    chain: &[Vec<u8>],
) -> Completion {
    let (last, head) = chain.split_last().expect("a chain");
    let mut reader = DatagramReader::new();
    let mut ignore = |_: IterationEvent<'_, '_>| {};
    for unit in head {
        dispatch_datagram_reassembling(unit, actions, engine, &mut reader, reasm, 0, &mut ignore);
    }
    let mut seen: Option<(usize, bool)> = None;
    let before = allocations();
    {
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let Some(put) = lent_put(&event) {
                seen = Some(put);
            }
        };
        dispatch_datagram_reassembling(last, actions, engine, &mut reader, reasm, 0, &mut sink);
    }
    let allocations = allocations() - before;
    let (at, intact) = seen.expect("the chain completed and its Put was lent");
    Completion {
        allocations,
        at,
        intact,
    }
}

/// Allocations of reading `unit`, a whole `Frame` of the same batch, where the link lent it:
/// the baseline the completion is held to. Where its Put lay is checked to lie in `unit`, so
/// the baseline is the lent read and not a copy.
fn read_a_lent_frame(actions: &Actions, engine: &mut Engine, unit: &[u8]) -> usize {
    let mut reader = DatagramReader::new();
    let mut seen: Option<(usize, bool)> = None;
    let before = allocations();
    {
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let Some(put) = lent_put(&event) {
                seen = Some(put);
            }
        };
        dispatch_datagram(unit, actions, engine, &mut reader, 0, &mut sink);
    }
    let spent = allocations() - before;
    let (at, intact) = seen.expect("the frame's Put was lent");
    assert!(intact, "the frame's Put is the one sent");
    assert!(
        unit.as_ptr_range().contains(&(at as *const u8)),
        "the frame's Put was read where the link lent it"
    );
    spent
}

/// Allocations the ROUTER makes completing the same chain with nothing done
/// with the bytes: the chain FSM's own work (its events and its release), which
/// is not the cost of the bytes and is subtracted out. Measured on a Router of
/// the same type, after a warm-up chain, over the borrowed ingest whose
/// delivery does nothing.
fn router_completion_cost(batch: &[u8]) -> usize {
    let mut reasm = TokioReassembly::new(ReassemblyConfig::new(8, 5_000));
    let mut measured = 0;
    for base in [10u8, 20] {
        for unit in fragments(batch, base) {
            let more = unit[0] & FRAGMENT_M != 0;
            let before = allocations();
            reasm.ingest(
                wz_session_core::reassembly_dispatch::Fragment {
                    peer_key: &[0x0A; 4],
                    reliable: true,
                    sn: u64::from(unit[1]),
                    more: u8::from(more),
                    payload: &unit[2..],
                    priority: Priority::DEFAULT,
                    markers: wz_session_core::extfragment::FragmentMarkers::NONE,
                },
                wz_session_core::sn::mask_from_res(0x02),
                0,
                |_| {},
            );
            if !more {
                measured = allocations() - before;
            }
        }
    }
    measured
}

/// THE CLAIM: the rejoined message is read in the pool slot it was staged
/// into, and completing the chain allocates nothing for its bytes: the
/// completion costs at most the Router's own work plus what reading the same
/// batch from a frame the link lent costs. A completion that copied the chain
/// out of its slot to read it would show the copy both by address and in the
/// count.
#[test]
fn a_rejoined_message_is_read_in_its_pool_slot_with_no_copy() {
    let _one = one_at_a_time();
    let batch = batch();
    let (actions, mut engine) = session();
    let mut reasm = TokioReassembly::new(ReassemblyConfig::new(8, 5_000));
    // Warm-up: whatever a first chain and a first frame set up once (the
    // slot's shared view among it) is not the steady state. The SNs run on
    // from one datagram to the next, so the receive's SN gate passes each.
    complete_one_chain(&mut reasm, &actions, &mut engine, &fragments(&batch, 10));
    let done = complete_one_chain(&mut reasm, &actions, &mut engine, &fragments(&batch, 13));
    read_a_lent_frame(&actions, &mut engine, &frame(&batch, 16));
    let read = read_a_lent_frame(&actions, &mut engine, &frame(&batch, 17));
    let router = router_completion_cost(&batch);
    assert!(done.intact, "the lent payload is the one sent");
    assert!(
        reasm.staging().slot_of(done.at as *const u8).is_some(),
        "the rejoined message was read in its reassembly pool slot, not in a copy \
         (completion allocated {}, the Router's own work {router}, a lent frame's read {read})",
        done.allocations
    );
    assert!(
        done.allocations <= router + read,
        "completing the chain allocated {} for its bytes",
        done.allocations.saturating_sub(router + read)
    );
}

/// The lifecycle through the production receive: a slot is held only while
/// its chain is staged. The rejoined message is read where it lies and nothing
/// of it is lent past the walk, so once the dispatch that completed the chain
/// returns, no chain is open, no slot is out of the pool, and the Router has
/// every slot to stage the next chain in.
#[test]
fn the_slot_is_free_for_the_next_chain_once_the_walk_returns() {
    let _one = one_at_a_time();
    let batch = batch();
    let (actions, mut engine) = session();
    let mut reasm = TokioReassembly::new(ReassemblyConfig::new(8, 5_000));
    let slots = wz_runtime_tokio::reassembly_pool_ap::SLOT_COUNT;
    let chain = fragments(&batch, 10);
    let (last, head) = chain.split_last().expect("a chain");
    let mut reader = DatagramReader::new();
    let mut ignore = |_: IterationEvent<'_, '_>| {};
    for unit in head {
        dispatch_datagram_reassembling(
            unit,
            &actions,
            &mut engine,
            &mut reader,
            &mut reasm,
            0,
            &mut ignore,
        );
    }
    assert_eq!(reasm.active_chains(), 1, "CONTROL: the chain is staged");
    assert_eq!(
        reasm.staging_available(),
        slots - 1,
        "CONTROL: the staged chain holds its slot"
    );
    let first = complete_one_chain(
        &mut reasm,
        &actions,
        &mut engine,
        std::slice::from_ref(last),
    );
    assert!(first.intact, "the chain completed into the Put sent");
    assert_eq!(reasm.active_chains(), 0, "the completed chain is closed");
    assert_eq!(reasm.staging().lent_out(), 0, "nothing of it is lent out");
    assert_eq!(
        reasm.staging_available(),
        slots,
        "its slot is available again"
    );
    let second = complete_one_chain(&mut reasm, &actions, &mut engine, &fragments(&batch, 13));
    assert!(second.intact, "the next chain is read as its own bytes");
    assert!(
        reasm.staging().slot_of(second.at as *const u8).is_some(),
        "the next chain is staged and read in a slot of the same pool"
    );
    assert_eq!(reasm.staging_available(), slots);
}
