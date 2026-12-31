// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A lean lowlatency unit read where it lies: what the receive path hands over of it, and what
//! that costs the heap, under an allocator that counts for the calling thread alone.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use wz_codecs::wire_const;
use wz_session_core::drive::{
    dispatch_datagram, dispatch_datagram_in, DatagramPath, DatagramReader, LentDatagram, ReadFor,
};
use wz_session_core::driver_loop::{EventSink, InPlaceRecord, IterationEvent};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::push_build::build_push_literal;

use super::world::establish_capability_pair_with_responder_engine;

/// Counts the allocations made by the current thread, so the other tests of this executable move
/// no number of this one.
struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call forwards to `System` unchanged; the only addition is a thread-local counter
// bump, which neither allocates nor unwinds.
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

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn allocations_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCATIONS.with(Cell::get);
    let out = f();
    (out, ALLOCATIONS.with(Cell::get) - before)
}

fn push(payload: &[u8]) -> Vec<u8> {
    build_push_literal("demo/lowlatency", payload)
        .expect("a literal put")
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec()
}

/// The bytes of a record the shared batch decoder read.
fn record_bytes(message: &NetworkMessage) -> Vec<u8> {
    match message {
        NetworkMessage::Push(push) => push
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec(),
        NetworkMessage::Oam(oam) => oam
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec(),
        other => panic!("only puts and an OAM were encoded: {other:?}"),
    }
}

/// The accepting session of a lowlatency pair reads a lean unit in place: each record is lent as
/// one event, a put costs the heap nothing, and each is, byte for byte and in wire order, the
/// record the shared batch decoder reads out of the same unit; a build that counts what it
/// receives counts each. A `KeepAlive` is no lean batch and is read as a transport message.
/// CONTROL: the batch decoder, whose records are the heap's, moves the allocator's count. Turned
/// red by a lean unit read into owned messages, a record of it dropped or read twice, or a
/// `KeepAlive` taken for a batch.
#[test]
fn a_lean_unit_is_read_in_place_and_handed_over_as_the_batch_decoder_reads_it() {
    let (pair, mut engine) = establish_capability_pair_with_responder_engine(|a| {
        a.set_lowlatency_offer(true);
    });
    let actions = pair.resp_actions;
    assert!(actions.is_lowlatency() && actions.is_established());
    let mut reader = DatagramReader::new();
    let mut read = |unit: &[u8], sink: &mut dyn FnMut(IterationEvent<'_, '_>)| {
        let to = ReadFor::new(&actions, actions.kernel_peer());
        dispatch_datagram(
            unit,
            to,
            &mut engine,
            &mut reader,
            0,
            &mut |event: IterationEvent<'_, '_>| sink(event),
        )
    };

    let oam = wz_codecs::lent::Oam {
        id: 7,
        ..Default::default()
    }
    .encode_to_vec();
    let one_put = push(b"lean");
    let two_puts = [push(b"one"), push(b"two")].concat();
    let put_then_oam = [push(b"three"), oam].concat();
    for (unit, puts) in [(&one_put, 1), (&two_puts, 2), (&put_then_oam, 1)] {
        let (messages, decoded_cost) = allocations_during(|| parse_frame_payload(unit));
        let messages = messages.expect("the unit decodes as a batch");
        assert_ne!(decoded_cost, 0, "CONTROL: an owned record is the heap's");
        let expected: Vec<Vec<u8>> = messages.iter().map(record_bytes).collect();

        let (mut handed, mut lent_puts) = (0, 0);
        #[cfg(feature = "transport-stats")]
        let counted_before = actions.tx.stats.report().rx.n_msgs_total();
        let (path, cost) = allocations_during(|| {
            read(unit, &mut |event| match event {
                IterationEvent::InPlace(record) => {
                    handed += 1;
                    lent_puts += usize::from(record.push().is_some());
                }
                IterationEvent::Poll(_) => handed += 1,
                _ => {}
            })
        });
        assert_eq!(path, DatagramPath::LowLatencyInPlace);
        assert_eq!(handed, expected.len(), "one event a record");
        assert_eq!(lent_puts, puts, "every put is lent where it lies");
        if puts == expected.len() {
            assert_eq!(
                cost, 0,
                "a unit of puts read in place costs the heap nothing"
            );
        }
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            actions.tx.stats.report().rx.n_msgs_total() - counted_before,
            expected.len(),
            "a counting build counts each record it reads in place"
        );

        let mut got: Vec<Vec<u8>> = Vec::new();
        read(unit, &mut |event| match event {
            IterationEvent::InPlace(lent) => got.push(match (lent.push(), lent.oam()) {
                (Some(push), _) => push.encode_to_vec(),
                (None, Some(oam)) => oam.encode_to_vec(),
                _ => panic!("only puts and an OAM were encoded"),
            }),
            other => panic!("only records are reported: {other:?}"),
        });
        assert_eq!(got, expected, "the records the batch decoder reads");
    }

    let path = read(&[wire_const::T_MID_KEEP_ALIVE], &mut |_| {});
    assert_eq!(path, DatagramPath::Control);
}

/// A lean unit its link keeps stops before the record its host takes no further, and a later lend of the
/// same bytes hands that record first: each once, in the order sent, the unit counted as one transport
/// message. The CONTROL is a link that keeps none, whose unit is read to its end at once. Turned red by
/// a lean unit read past where its host stopped, or from its start again (`lean_in_place`).
#[test]
fn a_lean_unit_its_link_keeps_is_read_on_from_where_its_host_stopped() {
    /// A host that takes one record a lend.
    #[derive(Default)]
    struct OneALend {
        handed: usize,
        seen: Vec<Vec<u8>>,
    }

    impl EventSink for OneALend {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn record(&mut self, record: InPlaceRecord<'_, '_>) {
            self.handed += 1;
            self.seen
                .extend(record.push().map(|push| push.encode_to_vec()));
        }

        fn takes_another(&mut self) -> bool {
            self.handed == 0
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    let (pair, mut engine) = establish_capability_pair_with_responder_engine(|a| {
        a.set_lowlatency_offer(true);
    });
    let actions = pair.resp_actions;
    let puts = [push(b"one"), push(b"two"), push(b"three")];
    let unit = puts.concat();
    for (kept, lends) in [(true, puts.len()), (false, 1)] {
        let mut reader = DatagramReader::new();
        let mut host = OneALend::default();
        #[cfg(feature = "transport-stats")]
        let counted_before = actions.tx.stats.report().rx.n_msgs_total();
        for lend in 1..=lends {
            host.handed = 0;
            let path = dispatch_datagram_in(
                LentDatagram::bytes(&unit).kept_by_link(kept),
                ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                &mut (),
                0,
                &mut host,
            );
            assert_eq!(path, DatagramPath::LowLatencyInPlace);
            assert_eq!(reader.resumes(), lend < lends, "{kept} {lend}");
        }
        assert_eq!(host.seen, puts, "{kept}: each once, in order");
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            actions.tx.stats.report().rx.n_msgs_total() - counted_before,
            puts.len(),
            "{kept}: each counted once"
        );
    }
}
