// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A subscriber whose callbacks share one machine, held as a column of its row: every entry is
//! walked under the session's lock, what a walk hands on keeps one order with the round's samples,
//! and what the round had no room for is handed in the next round, before the link is read again.

use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use wz_capi_port::column::{Column, ColumnOut, Entry, Handed, Staged};
use wz_capi_port::{EntityRow, SessionEngine, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleView;

use super::{open, until, CatchAll, Command, Engine, Router};

/// A machine that hands on each sample as it comes and, for a get's end, the record its tag names;
/// it keeps what the round refuses and stages it again when walked for it. On the first sample it
/// is handed it walks its own get's end from inside the hand, as a reply handed in a round does.
struct Machine {
    /// What it handed the program, in order.
    handed: Mutex<Vec<String>>,
    /// What the round refused, in the order staged.
    kept: Mutex<Vec<usize>>,
    /// The engine and the row, set once the column is attached.
    engine: AtomicPtr<Engine>,
    row: Mutex<Option<EntityRow>>,
    /// How many walks were made.
    walks: AtomicUsize,
    /// The engine's time the last sample and the last get's end were walked at.
    sample_ms: AtomicU64,
    end_ms: AtomicU64,
}

/// The machine's walk.
unsafe fn walk(at: *mut core::ffi::c_void, entry: Entry<'_>, now_ms: u64, staged: &mut dyn Staged) {
    // SAFETY: the column's place is a machine the test leaked.
    let machine = unsafe { &*at.cast::<Machine>() };
    machine.walks.fetch_add(1, Ordering::SeqCst);
    let mut kept = machine.kept.lock().unwrap();
    match entry {
        Entry::Sample(_) => {
            machine.sample_ms.store(now_ms, Ordering::SeqCst);
            staged.hand_entry();
        }
        Entry::GetEnd { tag } => {
            machine.end_ms.store(now_ms, Ordering::SeqCst);
            let at = usize::try_from(tag).expect("a small tag");
            if !staged.hand_held(at) {
                kept.push(at);
            }
        }
        Entry::Owed => {
            let mut left = Vec::new();
            for at in kept.drain(..) {
                if !left.is_empty() || !staged.hand_held(at) {
                    left.push(at);
                }
            }
            *kept = left;
        }
        _ => {}
    }
}

/// The machine's hand.
unsafe fn hand(at: *mut core::ffi::c_void, handed: Handed<'_>) {
    // SAFETY: as `walk`'s.
    let machine = unsafe { &*at.cast::<Machine>() };
    let first = match handed {
        Handed::Entry(sample) => {
            let payload = String::from_utf8(sample.payload().to_vec()).expect("text");
            let first = payload == "1";
            machine.handed.lock().unwrap().push(payload);
            first
        }
        Handed::Out(ColumnOut::Held(at)) => {
            machine.handed.lock().unwrap().push(format!("held {at}"));
            false
        }
        _ => false,
    };
    if first {
        let engine = machine.engine.load(Ordering::SeqCst);
        let row = machine.row.lock().unwrap().expect("attached");
        // SAFETY: the engine outlives every delivery of its session the test makes.
        unsafe { &*engine }.walk_column(row, Entry::GetEnd { tag: 7 });
    }
}

/// A get's hand-out walked from inside a round's delivery, which has no room for it then, reaches
/// the program in the next round, before what the link brings after it: the samples and the get's
/// end keep the order they were walked in, and the row's own callback is never called. Turned red
/// by a walk whose refused record is dropped (no `held 7`), or one moved into the round only after
/// the link was read again (`2` before `held 7`), or a sample walked at no time of the engine's
/// (`RoundDelivery::now_ms` left unset by the step).
#[test]
fn a_gets_hand_out_reaches_the_program_by_the_next_round_in_order() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let plain = std::sync::Arc::new(AtomicUsize::new(0));
    let called = plain.clone();
    let row = engine
        .declare_entity_on_wire(
            "demo/c/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |_: &dyn SampleView| {
                    called.fetch_add(1, Ordering::SeqCst);
                }),
            },
        )
        .expect("the session declares the subscriber")
        .id;
    let machine: &'static Machine = Box::leak(Box::new(Machine {
        handed: Mutex::default(),
        kept: Mutex::default(),
        engine: AtomicPtr::new(core::ptr::from_ref::<Engine>(&*engine).cast_mut()),
        row: Mutex::new(Some(row)),
        walks: AtomicUsize::new(0),
        sample_ms: AtomicU64::new(0),
        end_ms: AtomicU64::new(0),
    }));
    // SAFETY: the machine is leaked, and its walk and its hand read it through shared borrows.
    let column = unsafe {
        Column::new(
            core::ptr::NonNull::from(machine).cast::<core::ffi::c_void>(),
            walk,
            hand,
        )
    };
    engine
        .attach_column(row, column)
        .expect("a subscriber of the session holds a column");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });

    router.send(Command::Push("demo/c/a", b"1"));
    until(&engine, "the first sample and the get's end", || {
        machine.handed.lock().unwrap().len() >= 2
    });
    router.send(Command::Push("demo/c/b", b"2"));
    until(&engine, "the second sample", || {
        machine.handed.lock().unwrap().len() >= 3
    });
    assert_eq!(*machine.handed.lock().unwrap(), ["1", "held 7", "2"]);
    assert!(
        machine.kept.lock().unwrap().is_empty(),
        "nothing is left owed"
    );
    assert_eq!(
        plain.load(Ordering::SeqCst),
        0,
        "the row's own callback is not handed what its machine walks"
    );
    assert!(machine.walks.load(Ordering::SeqCst) >= 3);
    // The session's clock is the host's monotonic one, never 0 on a running host.
    let (sample_ms, end_ms) = (
        machine.sample_ms.load(Ordering::SeqCst),
        machine.end_ms.load(Ordering::SeqCst),
    );
    assert_ne!(
        sample_ms, 0,
        "a dispatched sample is walked at the step's time"
    );
    assert!(
        end_ms >= sample_ms,
        "the get's end, walked after the first sample, is walked no earlier"
    );
    assert!(
        end_ms <= engine.now_ms(),
        "a walk is made at the engine's time"
    );
}
