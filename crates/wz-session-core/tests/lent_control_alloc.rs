// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A control message written from the caller's own text costs the heap nothing
//! (fixed-memory step S9d), and an owned mirror of it costs it something.
//!
//! A declaration is written by its one writer (`lent_control::LentDeclaration`) into a buffer
//! the caller made before, and an Interest or a `ResponseFinal` is the codec's BORROWED view
//! over the caller's `&str`, with its one-entry extension chain inline, encoded into a buffer the
//! caller holds (here, an array on the stack, which is what the slot a link lends is). This file
//! counts the heap over the whole of that, for every message the module writes: the writer, and
//! the write into the buffer. Beside it, the same message as an owned mirror (a peer's
//! declaration from `wz-session-core-test-support`, `interest_build`,
//! `response_final_build`) and the owned mirror's own encode, which must cost the heap
//! something: that half is the instrument's control, the proof that a zero on the writer's side
//! is a measurement and not a counter that cannot see a `String` or a `Vec`.
//!
//! Only the allocations of the calling thread are counted, so the other tests of
//! this binary cannot move a number.
//!
//! Compiles with the declaration family and the `ResponseFinal` codec on, the
//! features the writers it counts are gated on, and with `alloc`, which the owned
//! mirrors, the control, are gated on: without them there is nothing to compare. The
//! declarations are counted where the build has a writer of every kind they name.
#![cfg(all(
    feature = "alloc",
    feature = "codec-declare",
    feature = "declare-final",
    feature = "codec-response-final"
))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use sce_forge_runtime::codec::{FrameText, SliceSink};
use wz_session_core::interest_build::{self as owned_interest, InterestKinds};
use wz_session_core::lent_control as lent;
use wz_session_core::response_final_build::build_response_final;
use wz_session_core::sample::QosLevel;

/// Counts the allocations made BY THE CURRENT THREAD.
struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call forwards to `System` unchanged; the only addition is a
// thread-local counter bump, which neither allocates nor unwinds.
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

fn allocations_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCATIONS.with(Cell::get);
    let out = f();
    (out, ALLOCATIONS.with(Cell::get) - before)
}

/// The slot a link would lend, as an array: the widest control message is a
/// few hundred bytes (`Declare::MAX_ENCODED_BYTES` is 612).
const SLOT: usize = 1024;

/// One window: build the writer's value and encode it into a buffer of the
/// caller's own. Returns the bytes written and what the heap saw.
macro_rules! lent_window {
    ($build:expr) => {{
        let mut slot = [0u8; SLOT];
        let (written, allocations) = allocations_during(|| {
            let message = $build;
            let mut sink = SliceSink::new(&mut slot);
            message.encode(&mut sink).expect("fits the slot");
            sink.position()
        });
        (slot[..written].to_vec(), allocations)
    }};
}

/// One window of a declaration: its one writer writes it into a buffer of the caller's own
/// (here, an array on the stack). Returns the bytes written and what the heap saw.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "liveliness-token",
    any(
        feature = "session-multicast",
        all(
            feature = "declare-keyexpr",
            feature = "declare-token",
            feature = "declare-undeclare"
        )
    )
))]
macro_rules! written_window {
    ($declaration:expr) => {{
        let mut slot = [0u8; SLOT];
        let (written, allocations) = allocations_during(|| {
            let declaration = $declaration;
            declaration
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .write_into(&mut slot)
                .expect("fits the slot")
        });
        (slot[..written].to_vec(), allocations)
    }};
}

/// What an owned mirror's encode gives: the bytes, or a `Result` of them on a
/// message whose encode can refuse a value.
trait Encoded {
    fn into_encoded(self) -> Vec<u8>;
}

impl Encoded for Vec<u8> {
    fn into_encoded(self) -> Vec<u8> {
        self
    }
}

impl Encoded for Result<Vec<u8>, sce_forge_runtime::codec::CodecError> {
    fn into_encoded(self) -> Vec<u8> {
        self.expect("the owned mirror is encodable")
    }
}

/// The same message as an owned mirror and the owned mirror's own encode.
macro_rules! owned_window {
    ($build:expr) => {{
        let (bytes, allocations) = allocations_during(|| {
            let message = $build;
            let encoded = message
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec()
                .into_encoded();
            encoded
        });
        (bytes, allocations)
    }};
}

/// Pair a writer's window with its owned mirror's and require: the writer's bytes are the
/// mirror's, the writer allocates nothing, the mirror allocates something (the control).
fn compare(
    wrong: &mut Vec<String>,
    name: &str,
    (lent_bytes, lent_allocations): (Vec<u8>, usize),
    (owned_bytes, owned_allocations): (Vec<u8>, usize),
) {
    println!("{name}: lent {lent_allocations} allocation(s), owned {owned_allocations}");
    if lent_bytes != owned_bytes {
        wrong.push(format!("{name}: the bytes differ"));
    }
    if lent_allocations != 0 {
        wrong.push(format!(
            "{name}: the writer made {lent_allocations} allocation(s)"
        ));
    }
    if owned_allocations == 0 {
        wrong.push(format!(
            "{name}: CONTROL, the owned mirror made no allocation, so a zero on the writer proves nothing"
        ));
    }
}

/// Every declaration the one writer writes costs the heap nothing, and a peer's owned
/// declaration of the same kind, the same bytes, costs it something.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "liveliness-token",
    any(
        feature = "session-multicast",
        all(
            feature = "declare-keyexpr",
            feature = "declare-token",
            feature = "declare-undeclare"
        )
    )
))]
#[test]
fn every_declaration_the_one_writer_writes_costs_the_heap_nothing() {
    use lent::LentDeclaration;
    use wz_session_core_test_support as fx;
    let mut wrong: Vec<String> = Vec::new();
    let key = "demo/control/key";
    // An interest's parts lend the key where it is held.
    let key_text = FrameText::new(key);
    // The retraction that names its key makes its body where its caller keeps it.
    let (named, named_allocations) = allocations_during(|| {
        lent::NamedKeyexpr::new(
            7,
            "tail",
            wz_session_core::limits::SessionLimits::BUILD.max_keyexpr_bytes_held(),
        )
        .unwrap()
    });
    if named_allocations != 0 {
        wrong.push(format!(
            "the named key made {named_allocations} allocation(s)"
        ));
    }
    let cases = [
        (
            "keyexpr",
            LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(5).unwrap(),
                suffix: key,
            },
            fx::declare(fx::decl_kexpr(5, key)),
        ),
        (
            "subscriber",
            LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some(key),
            },
            fx::declare(fx::decl_subscriber(1, 0, Some(key))),
        ),
        (
            "subscriber on an alias",
            LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 7,
                suffix: None,
            },
            fx::declare(fx::decl_subscriber(1, 7, None)),
        ),
        (
            "queryable with info",
            LentDeclaration::Queryable {
                id: 2,
                mapping_id: 0,
                suffix: Some(key),
                info: wz_session_core::queryable_info::QueryableInfo::local(true),
            },
            fx::declare(fx::decl_queryable_with_info(2, 0, Some(key), true, 0)),
        ),
        (
            "token",
            LentDeclaration::Token {
                id: 3,
                mapping_id: 0,
                suffix: Some(key),
            },
            fx::declare(fx::decl_token(3, 0, Some(key))),
        ),
        (
            "keyexpr retraction",
            LentDeclaration::UndeclareKeyexpr { mapping_id: 5 },
            fx::declare(fx::undecl_kexpr(5)),
        ),
        (
            "subscriber retraction",
            LentDeclaration::UndeclareSubscriber { id: 1, key: None },
            fx::declare(fx::undecl_subscriber(1)),
        ),
        (
            "queryable retraction",
            LentDeclaration::UndeclareQueryable { id: 2, key: None },
            fx::declare(fx::undecl_queryable(2)),
        ),
        (
            "token retraction",
            LentDeclaration::UndeclareToken { id: 3, key: None },
            fx::declare(fx::undecl_token(3)),
        ),
        (
            "subscriber retraction naming its key",
            LentDeclaration::UndeclareSubscriber {
                id: 1,
                key: Some(named.ext()),
            },
            fx::declare(fx::undecl_subscriber_naming(1, 7, "tail")),
        ),
        (
            "final reply",
            LentDeclaration::FinalReply { interest_id: 9 },
            fx::answering(fx::declare(fx::decl_final()), 9),
        ),
        (
            "subscriber reply",
            LentDeclaration::SubscriberReply {
                interest_id: 9,
                subscriber_id: 1,
                keyexpr: key,
            },
            fx::answering(fx::declare(fx::decl_subscriber(1, 0, Some(key))), 9),
        ),
    ];
    for (name, declaration, peer) in cases {
        compare(
            &mut wrong,
            name,
            written_window!(declaration),
            owned_window!(fx::stamped(peer)),
        );
    }
    // The token reply's envelope carries no `ext_qos`, as the token responder's does not.
    compare(
        &mut wrong,
        "token reply",
        written_window!(LentDeclaration::TokenReply {
            token_id: 0,
            keyexpr: key,
            interest_id: 9,
        }),
        owned_window!(fx::answering(
            fx::declare(fx::decl_token(0, 0, Some(key))),
            9
        )),
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Every Interest and `ResponseFinal` writer costs the heap nothing, and its owned builder
/// costs it something.
#[test]
fn every_interest_writer_costs_the_heap_nothing_and_its_builder_costs_it_something() {
    let mut wrong: Vec<String> = Vec::new();
    let key = "demo/control/key";
    compare(
        &mut wrong,
        "interest subscribers",
        lent_window!(lent::interest(
            11,
            InterestKinds::SUBSCRIBERS,
            true,
            true,
            false,
            0,
            Some(&key_text)
        )
        .unwrap()),
        owned_window!(
            owned_interest::build_interest_subscribers(11, true, true, 0, Some(key)).unwrap()
        ),
    );
    compare(
        &mut wrong,
        "interest propagated",
        lent_window!(lent::interest_propagated(
            lent::interest(
                11,
                InterestKinds::QUERYABLES,
                true,
                false,
                true,
                0,
                Some(&key_text)
            )
            .unwrap()
        )),
        owned_window!(owned_interest::build_interest_propagated(
            11,
            InterestKinds::QUERYABLES,
            true,
            false,
            Some((0, Some(key)))
        )
        .unwrap()),
    );
    compare(
        &mut wrong,
        "interest final",
        lent_window!(lent::interest_final(11)),
        owned_window!(owned_interest::build_interest_final(11)),
    );
    compare(
        &mut wrong,
        "response_final",
        lent_window!(lent::ResponseFinalOf {
            request_id: 13,
            qos: QosLevel::DEFAULT
        }),
        owned_window!(build_response_final(13, QosLevel::DEFAULT)),
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}
