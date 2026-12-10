// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The heap texts and byte buffers a door appends to, met by a full heap: each append is refused
//! and leaves what it appended to as it was, where an append that grows a `Vec` the infallible way
//! would end the program. The heap is made full for the calling thread by this executable's own
//! allocator, which refuses every allocation of a thread that asks, which is why the file is an
//! executable of its own.
#![cfg(feature = "alloc")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_session_core::bounded::{
    heap_copy, insert_heap_row, push_heap_bytes, push_heap_text, BoundedVec, CapacityFull, Heap,
    TextBacking,
};
use wz_session_core::encoding_hint::try_parts_to_bytes;
use wz_session_core::json5::{parse, Json5Value};
use wz_session_core::keyexpr_canon::{check_outbound_keyexpr_pico_safe, OutboundKeyexprError};
use wz_session_core::locality::Locality;
use wz_session_core::pubsub::SubscriberTable;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::SampleKind;
use wz_session_core::sink::{SampleRef, SampleSink};
use wz_session_core::table_growth::GrownRows;
use wz_session_core::text_out::{HeapText, TextOut};

thread_local! {
    /// Whether every allocation this thread asks for is refused.
    static REFUSING: Cell<bool> = const { Cell::new(false) };
}

/// The system's allocator, refusing every allocation of a thread inside [`refused`].
struct RefusingAllocator;

// SAFETY: every call is the system allocator's, with the arguments it was given, or a refusal
// (null), which hands out no memory.
unsafe impl GlobalAlloc for RefusingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if REFUSING.try_with(Cell::get).unwrap_or(false) {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller's.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static GLOBAL: RefusingAllocator = RefusingAllocator;

/// `run`'s answer, every allocation of the calling thread refused while it runs.
fn refused<R>(run: impl FnOnce() -> R) -> R {
    REFUSING.with(|refusing| refusing.set(true));
    let answer = run();
    REFUSING.with(|refusing| refusing.set(false));
    answer
}

/// An append the heap has no room for is refused with the buffer as it was, and one it has room
/// for appends every byte; an empty append asks for no room. Turned red by `push_heap_bytes`
/// growing with `extend_from_slice`, which ends the process on the refusal.
#[test]
fn a_byte_append_the_heap_refuses_leaves_the_buffer_as_it_was() {
    let mut bytes = Vec::new();
    assert!(push_heap_bytes(&mut bytes, b"ab").is_ok());
    bytes.shrink_to_fit();
    assert!(refused(|| push_heap_bytes(&mut bytes, b"cdef")).is_err());
    assert_eq!(bytes, b"ab");
    assert!(refused(|| push_heap_bytes(&mut bytes, b"")).is_ok());
    assert!(push_heap_bytes(&mut bytes, b"cd").is_ok());
    assert_eq!(bytes, b"abcd");
}

/// A copy the heap has no room for is none, and an empty one takes no room. Turned red by
/// `heap_copy` made with `to_vec`.
#[test]
fn a_copy_the_heap_refuses_is_none() {
    assert_eq!(refused(|| heap_copy(b"schema")), None);
    assert_eq!(refused(|| heap_copy(b"")), Some(Vec::new()));
    assert_eq!(heap_copy(b"schema"), Some(b"schema".to_vec()));
}

/// A heap text refuses a text and a character the heap has no room for, the text as it was,
/// through its own append and through the backing a bounded string keeps. Turned red by the
/// `String` backing appending with `String::push_str` or `String::push`.
#[test]
fn a_heap_text_refuses_what_the_heap_has_no_room_for() {
    let mut text = String::new();
    assert!(push_heap_text(&mut text, "key").is_ok());
    text.shrink_to_fit();
    assert!(refused(|| push_heap_text(&mut text, "/expr")).is_err());
    assert!(refused(|| TextBacking::push_str(&mut text, "/expr")).is_err());
    assert_eq!(
        refused(|| TextBacking::push(&mut text, '/')).map_err(|CapacityFull(c)| c),
        Err('/'),
        "the refused character is handed back"
    );
    assert_eq!(text, "key");
    assert!(TextBacking::push(&mut text, 'é').is_ok());
    assert!(TextBacking::push_str(&mut text, "/x").is_ok());
    assert_eq!(text, "keyé/x");
}

/// A keyexpr that would end a zenoh-pico peer is refused whatever the heap holds: with room, the
/// refusal quotes it; with none, it quotes nothing. Turned red by the quote made with
/// `to_string`, which ends the process on the refusal.
#[test]
fn a_refused_keyexpr_is_refused_on_a_full_heap_with_no_quote() {
    match check_outbound_keyexpr_pico_safe("**/c/*") {
        Err(OutboundKeyexprError::PicoBugThreeFamily {
            keyexpr,
            offending_chunk,
        }) => {
            assert_eq!(keyexpr, "**/c/*");
            assert_eq!(offending_chunk, "*");
        }
        other => panic!("CONTROL: refused with the quote, got {other:?}"),
    }
    match refused(|| check_outbound_keyexpr_pico_safe("**/c/*")) {
        Err(OutboundKeyexprError::PicoBugThreeFamily {
            keyexpr,
            offending_chunk,
        }) => {
            assert!(keyexpr.is_empty() && offending_chunk.is_empty());
        }
        other => panic!("refused with no quote, got {other:?}"),
    }
    assert_eq!(
        refused(|| check_outbound_keyexpr_pico_safe("home/temp")),
        Ok(())
    );
}

/// An encoding the heap has no room to render is none, and one that renders to nothing takes no
/// room; with room it is rendered. Turned red by `try_parts_to_bytes` growing its buffer with
/// `extend_from_slice`, which ends the process on the refusal.
#[test]
fn an_encoding_the_heap_has_no_room_to_render_is_none() {
    let schema = Some(&b"utf8"[..]);
    assert_eq!(refused(|| try_parts_to_bytes((4 << 1) | 1, schema)), None);
    assert_eq!(
        refused(|| try_parts_to_bytes(1000 << 1, None)),
        Some(Vec::new()),
        "an id of no name and no schema renders to nothing"
    );
    assert_eq!(
        try_parts_to_bytes((4 << 1) | 1, schema),
        Some(b"text/plain;utf8".to_vec())
    );
}

/// A planner the heap has no room for is none, where an allocation that ends the process on the
/// refusal would end this test; one the heap has room for holds no peer. Turned red by
/// `PeerPlanner::try_boxed` answering a refusal with `handle_alloc_error`.
#[cfg(feature = "session-unicast")]
#[test]
fn a_planner_the_heap_refuses_is_none() {
    type Plan = wz_session_core::peer_planner::PeerPlanner<u8, u64, 4, 6>;
    assert!(refused(Plan::try_boxed).is_none());
    let planner = Plan::try_boxed().expect("the heap has room");
    assert_eq!(planner.state(&1), None);
}

/// A document read on a heap with no room is refused with the reader's word for that, which is
/// not a fault of the document, and one that asks for no memory still reads. Turned red by the
/// parser growing a member list, an element list or a string the infallible way, which ends the
/// process on the refusal.
#[test]
fn a_document_the_heap_has_no_room_for_is_refused_as_no_room() {
    let document = "{mode: 'peer', connect: {endpoints: ['tcp/1.2.3.4:7447']}}";
    let refusal = refused(|| parse(document)).expect_err("the heap has no room");
    assert!(refusal.is_no_room(), "{refusal}");
    for elements in ["[true, null]", "['x']", "[7]"] {
        let refusal = refused(|| parse(elements)).expect_err(elements);
        assert!(refusal.is_no_room(), "{elements}: {refusal}");
    }
    assert_eq!(
        refused(|| parse("{}")),
        Ok(Json5Value::Object(Vec::new())),
        "an empty object asks for no memory"
    );
    assert_eq!(refused(|| parse("true")), Ok(Json5Value::Bool(true)));
    // CONTROL: the same document reads with room, and a malformed one is a fault of the document.
    assert!(parse(document).is_ok());
    let fault = parse("{mode: }").expect_err("no value");
    assert!(!fault.is_no_room(), "{fault}");
}

/// A copy, a text and a leaf walk of a value on a heap with no room are refusals, where `clone`
/// and `to_json5_text` would end the process; a value that holds no memory copies. Turned red by
/// `try_clone` copying with `clone` or `to_owned`, or the text growing a `String`.
#[test]
fn a_copy_text_or_walk_the_heap_has_no_room_for_is_refused() {
    let value = parse("{a: ['x', 1], b: {c: null}}").expect("a document");
    assert!(refused(|| value.try_clone()).is_err());
    assert!(refused(|| value.try_to_json5_text()).is_err());
    assert!(refused(|| value.try_for_each_leaf::<CapacityFull<()>>("", |_, _| Ok(()))).is_err());
    assert_eq!(
        refused(|| Json5Value::Null.try_clone()).ok(),
        Some(Json5Value::Null)
    );
    // CONTROL: with room each answers what the infallible form does.
    assert_eq!(value.try_clone().ok(), Some(value.clone()));
    assert_eq!(value.try_to_json5_text().ok(), Some(value.to_json5_text()));
}

/// A heap text refuses a write the heap has no room for, writes nothing after it and answers the
/// refusal at its end; one with room hands out every piece. Turned red by a sink that keeps
/// writing past a refusal or answers the text it holds after one.
#[test]
fn a_heap_text_answers_a_refused_write_at_its_end() {
    let mut text = HeapText::new();
    refused(|| text.push_str("key"));
    text.push_str("/expr");
    assert!(text.finish().is_err());
    let mut whole = HeapText::new();
    whole.push_str("key");
    whole.push('/');
    whole.push_u64(7);
    assert_eq!(whole.finish().ok().as_deref(), Some("key/7"));
}

/// A row placed at an index moves the rows from there one down and takes that place, at the
/// front, in the middle and past the last row; an index beyond that, or a heap with no room for
/// one more row, hands the row back with the rows as they were. Turned red by `insert_heap_row`
/// placing with `Vec::insert`, which asserts the index and ends the process on the refusal.
#[test]
fn a_row_is_placed_at_its_index_or_handed_back() {
    let mut rows = vec![20u32, 40];
    assert!(insert_heap_row(&mut rows, 1, 30).is_ok());
    assert!(insert_heap_row(&mut rows, 0, 10).is_ok());
    assert!(insert_heap_row(&mut rows, 4, 50).is_ok());
    assert_eq!(rows, [10, 20, 30, 40, 50]);
    assert!(matches!(
        insert_heap_row(&mut rows, 6, 70),
        Err(CapacityFull(70))
    ));
    rows.shrink_to_fit();
    assert!(matches!(
        refused(|| insert_heap_row(&mut rows, 2, 25)),
        Err(CapacityFull(25))
    ));
    assert_eq!(rows, [10, 20, 30, 40, 50]);
    let mut texts = vec![String::from("b")];
    assert!(insert_heap_row(&mut texts, 0, String::from("a")).is_ok());
    assert_eq!(texts, ["a", "b"]);
}

/// A table's grown rows add no row on a heap with no room for one, and `init` is not called;
/// with room the row is added past the last and its index answered. Turned red by `grow_with`
/// growing with `reserve`, which ends the process on the refusal.
#[test]
fn a_grown_row_the_heap_has_no_room_for_is_not_added() {
    let mut rows: Vec<u32> = GrownRows::empty();
    // SAFETY: each `init` writes a whole row.
    assert_eq!(
        unsafe {
            rows.grow_with(|cell| {
                cell.write(7);
            })
        },
        Some(0)
    );
    rows.shrink_to_fit();
    let mut called = false;
    // SAFETY: as above.
    let refused_row = refused(|| unsafe {
        rows.grow_with(|cell| {
            called = true;
            cell.write(8);
        })
    });
    assert_eq!(refused_row, None);
    assert!(!called, "a row that cannot be added is not written");
    assert_eq!(GrownRows::rows(&rows), &[7]);
    // SAFETY: as above.
    assert_eq!(
        unsafe {
            rows.grow_with(|cell| {
                cell.write(9);
            })
        },
        Some(1)
    );
    assert_eq!(GrownRows::rows(&rows), &[7, 9]);
}

/// A table of the heap policy met by a full heap refuses the row, the slice and the room to make,
/// and holds what it held; with room each is taken. Turned red by the heap's sequence growing with
/// `Vec::push` or `Vec::extend_from_slice`, which end the process on the refusal, or by a push
/// that answers `Ok` without the row.
#[test]
fn a_heap_table_refuses_a_row_the_heap_has_no_room_for() {
    // Empty, so it holds no room and every row asks the heap.
    let mut rows: BoundedVec<u8, 4, Heap> = BoundedVec::default();
    assert!(matches!(refused(|| rows.push(2)), Err(CapacityFull(2))));
    assert!(refused(|| rows.extend_from_slice(&[2, 3])).is_err());
    let mut made = false;
    assert!(!refused(|| rows.push_with(|| {
        made = true;
        2
    })));
    assert!(!made, "a row with no room is not made");
    assert!(rows.is_empty());
    assert!(rows.push(1).is_ok());
    assert!(rows.extend_from_slice(&[2, 3]).is_ok());
    assert!(rows.push_with(|| 4));
    assert_eq!(&rows[..], &[1, 2, 3, 4]);
}

/// A subscriber's sink that counts what it is handed.
struct Count(Arc<AtomicUsize>);

impl SampleSink for Count {
    fn deliver(&mut self, _sample: &SampleRef<'_>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// What two subscriptions, on `a/x` and `a/y`, are handed of three messages on `a/x` and two
/// on `a/y`, through a table whose match cache was sized to eight slots with the heap's room
/// `refusing` or not, and how many slots the cache holds.
fn delivered_with_cache(refusing: bool) -> (usize, usize, usize) {
    let (x, y) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let mut table: SubscriberTable<Count, Heap> = SubscriberTable::default();
    for (key, count) in [("a/x", &x), ("a/y", &y)] {
        table
            .register_sink(key, Locality::Any, Count(count.clone()))
            .expect("a heap table with room grows");
    }
    if refusing {
        refused(|| table.limit_memo_to(8));
    } else {
        table.limit_memo_to(8);
    }
    for key in ["a/x", "a/y", "a/x", "a/y", "a/x"] {
        let sample = SampleRef::new(key, b"v", SampleKind::Put, Reliability::Reliable);
        assert_eq!(table.dispatch_borrowed(&sample, true), 1, "{key}");
    }
    (
        table.memo_slot_count(),
        x.load(Ordering::Relaxed),
        y.load(Ordering::Relaxed),
    )
}

/// The receive match cache sized on a full heap holds the slots it had room for, none here, and
/// every message is handed to the subscriptions it was handed to through a full cache. Turned
/// red by the slots growing the infallible way, which ends the process, by a refused slot counted
/// as held, or by a delivery that depends on the cache holding a slot.
#[test]
fn a_match_cache_the_heap_has_no_room_for_holds_fewer_slots_and_delivers_the_same() {
    assert_eq!(delivered_with_cache(false), (8, 3, 2));
    assert_eq!(delivered_with_cache(true), (0, 3, 2));
}
