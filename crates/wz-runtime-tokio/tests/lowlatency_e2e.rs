// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "transport-lowlatency",
    feature = "transport-unicast",
    feature = "transport-link-tcp"
))]

//! A lean lowlatency unit read where it lies, by the in-place receive path, under a counting
//! allocator, which is why this file is its own executable. That the lean transport runs only when
//! both ends offer it, and that a put then leaves as a bare network message, are the cooperative
//! engine's tests (`crates/wz-capi-coop/src/tests/transport_mode.rs`).

use std::sync::Arc;

use wz_codecs::wire_const;
use wz_runtime_tokio::session_glue::SessionLinkActions;
use wz_runtime_tokio_test_support::establish_capability_pair_with_responder_engine;

const KEYEXPR: &str = "demo/lowlatency";

/// Counts the allocations made BY THE CURRENT THREAD, so the parallel tests of
/// this binary (each on its own runtime) cannot move each other's numbers.
struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// SAFETY: every call forwards to `System` unchanged; the only addition is a
// thread-local counter bump, which neither allocates nor unwinds.
unsafe impl std::alloc::GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { std::alloc::System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { std::alloc::System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn allocations_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCATIONS.with(std::cell::Cell::get);
    let out = f();
    (out, ALLOCATIONS.with(std::cell::Cell::get) - before)
}

/// A lean lowlatency unit is read WHERE IT LIES
/// by the in-place receive path (`wz_session_core::drive::dispatch_datagram`,
/// the MCU loop's under `rx-in-place`), as a `Frame`'s payload is: each record
/// is lent as an `IterationEvent::InPlace`, and nothing about the unit is
/// copied.
///
/// Measured on the established acceptor of a lowlatency pair, under a counting
/// allocator. And byte for byte: each record handed over in place is the record
/// the shared batch decoder reads out of the same unit. The
/// generic in-place path runs here over the AP runtime because no MCU crate
/// forwards `transport-lowlatency`; the function is the one the MCU pump calls.
///
/// The zero-heap claim is the claim of a build WITHOUT `transport-stats`: the
/// counters classify a record by reading its owned message, so a build that has
/// them hands every Put over owned (three allocations for one Put: its key
/// expression, its payload and the owned message itself) and the test then
/// asserts what that build promises instead, that nothing it read went
/// uncounted. The lowlatency lane builds without the counters and runs the
/// zero-heap arm; the lane that turns every feature on runs the counting arm.
#[tokio::test(flavor = "current_thread")]
async fn a_lean_unit_is_read_in_place_and_handed_over_as_the_batch_decoder_reads_it() {
    use wz_session_core::drive::{dispatch_datagram, DatagramPath};
    use wz_session_core::driver_loop::IterationEvent;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    // Read through the engine that took the responder's handshake: a link reads data by the step
    // its session stands in.
    let (pair, mut engine) = establish_capability_pair_with_responder_engine(
        true,
        true,
        |a: &Arc<SessionLinkActions>| {
            a.set_lowlatency_offer(true);
        },
    )
    .await;
    let actions = pair.resp_actions;
    assert!(actions.is_lowlatency() && actions.is_established());
    let mut reader = wz_session_core::drive::DatagramReader::new();

    let push = |payload: &[u8]| {
        wz_session_core::push_build::build_push_literal(KEYEXPR, payload)
            .expect("a literal Put")
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec()
    };
    let oam = wz_codecs::lent::Oam {
        id: 7,
        ..Default::default()
    }
    .encode_to_vec();
    let one_put = push(b"lean");
    let two_puts = [push(b"one"), push(b"two")].concat();
    let put_then_oam = [push(b"three"), oam.clone()].concat();

    for unit in [&one_put, &two_puts, &put_then_oam] {
        // What the shared batch decoder reads out of the same unit: a lean unit is a bare batch.
        let messages = parse_frame_payload(unit).expect("the unit decodes as a batch");
        let expected: Vec<Vec<u8>> = messages.iter().map(record_bytes).collect();
        let puts = messages
            .iter()
            .filter(|message| matches!(message, NetworkMessage::Push(_)))
            .count();

        // In place, with an observer that keeps nothing: what the path costs.
        let mut handed = 0usize;
        let mut lent_puts = 0usize;
        #[cfg(feature = "transport-stats")]
        let counted_before = actions.tx.stats.report().rx.n_msgs_total();
        let (path, in_place_cost) = allocations_during(|| {
            dispatch_datagram(
                unit,
                wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                0,
                &mut |event: IterationEvent<'_, '_>| match event {
                    IterationEvent::InPlace(record) => {
                        handed += 1;
                        lent_puts += usize::from(record.push().is_some());
                    }
                    IterationEvent::Poll(_) => handed += 1,
                    _ => {}
                },
            )
        });
        assert_eq!(path, DatagramPath::LowLatencyInPlace);
        assert_eq!(handed, expected.len(), "one event per record");

        // Every build lends each Put where it lies, the counting build too: its counters
        // classify a lent record by the message its bytes decode to (`RecordClass` in the
        // session core's network_message module), so a build that counts receives as one that does not,
        // and costs the heap nothing for it.
        assert_eq!(lent_puts, puts, "every Put is lent where it lies");
        if puts == expected.len() {
            assert_eq!(
                in_place_cost, 0,
                "a lean unit of Puts read in place costs the heap nothing"
            );
        }
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            actions.tx.stats.report().rx.n_msgs_total() - counted_before,
            expected.len(),
            "a counting build counts each record it reads in place"
        );

        // Byte for byte, in wire order.
        let mut got: Vec<Vec<u8>> = Vec::new();
        dispatch_datagram(
            unit,
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            0,
            &mut |event: IterationEvent<'_, '_>| match event {
                IterationEvent::InPlace(lent) => got.push(match (lent.push(), lent.oam()) {
                    (Some(push), _) => push.encode_to_vec(),
                    (None, Some(oam)) => oam.encode_to_vec(),
                    _ => panic!("only Puts and an OAM were encoded"),
                }),
                other => panic!("only records are reported: {other:?}"),
            },
        );
        assert_eq!(got, expected, "the records the batch decoder reads");
    }

    // A KeepAlive is not a lean batch: it is read as a transport message.
    let keep_alive = [wire_const::T_MID_KEEP_ALIVE];
    let path = dispatch_datagram(
        &keep_alive,
        wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
        &mut engine,
        &mut reader,
        0,
        &mut |_: IterationEvent<'_, '_>| {},
    );
    assert_eq!(path, DatagramPath::Control);
}

/// A decoded record's wire bytes: what both paths are compared by.
fn record_bytes(message: &wz_session_core::network_message::NetworkMessage) -> Vec<u8> {
    use wz_session_core::network_message::NetworkMessage;
    match message {
        NetworkMessage::Push(push) => push
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec(),
        NetworkMessage::Oam(oam) => oam
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec(),
        other => panic!("only Puts and an OAM were encoded: {other:?}"),
    }
}
