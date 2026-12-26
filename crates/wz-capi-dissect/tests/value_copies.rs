// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a read of the first bytes of each value takes from the allocator, held
//! to those bytes and not to the size of the messages they are of.
//!
//! A consumer that shows a preview of each value asks for its first bytes
//! (`max_value_bytes`). The document is short either way; what this gate holds is
//! that making it is too: that no walk joins a message that came in pieces, copies
//! its payload or keeps it, on the way to the bytes written.
//!
//! Every case is asked of two captures that differ in the size of their payloads
//! alone: as many messages in as many fragments each, so the rows walked, the
//! questions answered and the documents written are the same. What the allocator
//! is asked for over the large ones may exceed what it is asked for over the small
//! ones by less than one fragment of one message. A format that has to go over
//! every byte of a payload puts it together, in one buffer the handle keeps: over
//! such a one the first call may ask for that buffer, and no call after it for
//! anything that follows the size. The same calls without a limit
//! are held to take at least what they hand over, which is what tells a counter
//! that sees the copies from one that does not.
//!
//! The judgment is in bytes, not time: a byte count does not move with the host.
//! The counter is per thread, and everything this reads runs on the calling
//! thread.

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{c_char, CStr};

use wz_capi_dissect::live::LiveDissection;
use wz_capi_dissect::{
    wz_dissect_live_close, wz_dissect_live_field_values_asked, wz_dissect_live_follow,
    wz_dissect_live_follow_next, wz_dissect_live_memory, wz_dissect_live_open,
    wz_dissect_live_open_with, wz_dissect_live_push, wz_dissect_live_release_containers,
    wz_dissect_live_row_facts_limited, wz_dissect_string_free, WzDissectLiveOptions,
    WzDissectValueQuestion, WZ_DISSECT_LIMITS_LIVE_TAP, WZ_DISSECT_OK,
};
use wz_capture::fixtures::{message_stream_capture_in_pieces, LARGEST_PIECE};

thread_local! {
    /// Bytes this thread has asked the allocator for. `const`-initialised, so
    /// reading it never allocates.
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: every call is forwarded to the system allocator unchanged; the counter
// only observes the sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ASKED.try_with(|c| c.set(c.get() + layout.size()));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = ASKED.try_with(|c| c.set(c.get() + new_size));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// What `call` asks the allocator for, in bytes.
fn asked(call: impl FnOnce()) -> usize {
    let before = ASKED.with(Cell::get);
    call();
    ASKED.with(Cell::get) - before
}

/// Messages of one capture.
const MESSAGES: usize = 3;
/// Fragments of one message, in every capture.
const PIECES: usize = 34;
/// A payload that fills them with the largest pieces a stream carries, and one
/// that fills them with pieces a tenth as long, which are still longer than what
/// a walk goes through to find where a row's payload begins: a shorter row is read
/// whole, by other steps. Each message has a header of its own before its payload,
/// so the last piece is part full.
const LARGE: usize = LARGEST_PIECE * PIECES - LARGEST_PIECE / 2;
const SMALL_PIECE: usize = LARGEST_PIECE / 10;
const SMALL: usize = SMALL_PIECE * PIECES - SMALL_PIECE / 2;
/// The first bytes of a value a call writes.
const FIRST: u64 = 64;

/// A payload a rule reads, of about the length asked for.
struct Case {
    declarations: &'static CStr,
    /// The path of its large value.
    path: &'static CStr,
    /// Whether the rule's format goes over every byte of a payload.
    goes_over_all: bool,
    payload: fn(usize) -> Vec<u8>,
}

const CASES: [Case; 7] = [
    Case {
        declarations: c"large/**=text",
        path: c"$",
        goes_over_all: false,
        payload: |length| vec![b'a'; length],
    },
    // Two numbers around a message that holds the large value.
    Case {
        declarations: c"#@image.proto=\"syntax = \\\"proto3\\\"; package syn; message Pixels { uint32 step = 1; bytes data = 2; } message Image { uint32 id = 1; Pixels pixels = 2; uint32 after = 3; }\"\nlarge/**=protobuf@syn.Image",
        path: c"2.2",
        goes_over_all: false,
        payload: |length| {
            let pixels = [vec![0x08, 0x03], field_of(2, &vec![7; length])].concat();
            [vec![0x08, 0x01], field_of(2, &pixels), vec![0x18, 0x09]].concat()
        },
    },
    // Each below holds the large value between two numbers too.
    Case {
        declarations: c"#@syn_msgs/msg/Image.msg=\"uint32 id\\nuint8[] data\\nuint32 after\"\nlarge/**=cdr@syn_msgs/msg/Image",
        path: c"$.data",
        goes_over_all: false,
        payload: |length| {
            let length = length / 4 * 4;
            let count = u32::try_from(length).expect("a short payload").to_le_bytes();
            [&[0, 1, 0, 0, 1, 0, 0, 0], &count[..], &vec![7; length], &[9, 0, 0, 0]].concat()
        },
    },
    Case {
        declarations: c"#record=id:u32le,data:rest\nlarge/**=record",
        path: c"data",
        goes_over_all: false,
        payload: |length| [vec![1, 0, 0, 0], vec![7; length]].concat(),
    },
    Case {
        declarations: c"large/**=cbor",
        path: c"$.data",
        goes_over_all: false,
        payload: |length| {
            let count = u32::try_from(length).expect("a short payload").to_be_bytes();
            [&b"\xa3\x62id\x01\x64data\x5a"[..], &count, &vec![7; length], b"\x65after\x09"]
                .concat()
        },
    },
    Case {
        declarations: c"large/**=json",
        path: c"$.data",
        goes_over_all: true,
        payload: |length| {
            let data = "a".repeat(length);
            format!("{{\"id\":1,\"data\":\"{data}\",\"after\":9}}").into_bytes()
        },
    },
    // With no schema a value is text, a message or bytes by all of its bytes.
    Case {
        declarations: c"large/**=protobuf",
        path: c"2",
        goes_over_all: true,
        payload: |length| {
            [vec![0x08, 0x01], field_of(2, &vec![b'a'; length]), vec![0x18, 0x09]].concat()
        },
    },
];

/// A length-delimited protobuf field: its number, below 16, and its bytes.
fn field_of(number: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![number << 3 | 2];
    let mut len = body.len();
    while len > 0x7f {
        out.push(len as u8 | 0x80);
        len >>= 7;
    }
    out.push(len as u8);
    out.extend_from_slice(body);
    out
}

/// A handle that was pushed every packet of a capture.
struct Tap(*mut LiveDissection);

impl Tap {
    fn of(file: &[u8]) -> Self {
        let options = WzDissectLiveOptions {
            size: core::mem::size_of::<WzDissectLiveOptions>(),
            limits: WZ_DISSECT_LIMITS_LIVE_TAP,
            serial_link_type_count: 0,
            serial_link_types: core::ptr::null(),
            frames_per_flow: 0,
            frames_total: 0,
            stream_bytes_per_direction: 0,
            reassembly_window_ms: 0,
            chain_bytes: 2 * LARGE as u64,
            stream_bytes_total: 0,
        };
        let mut handle: *mut LiveDissection = core::ptr::null_mut();
        // SAFETY: both pointers are to live locals, and `options` states its size.
        let rc = unsafe { wz_dissect_live_open_with(&options, &mut handle) };
        assert_eq!(rc, WZ_DISSECT_OK);
        let capture = wz_capture::pcap::parse(file).expect("the fixture is a capture");
        for (n, packet) in capture.packets.iter().enumerate() {
            let bytes = &packet.data;
            // SAFETY: `handle` was opened above, and the bytes are `packet`'s.
            let rc = unsafe {
                wz_dissect_live_push(handle, 1, 1_000 + n as u64, bytes.as_ptr(), bytes.len())
            };
            assert_eq!(rc, WZ_DISSECT_OK);
        }
        Self(handle)
    }

    /// The values door's document of `case`'s value within `limit`, 0 for none.
    fn values(&self, case: &Case, selector: &CStr, limit: u64) -> String {
        let question = WzDissectValueQuestion {
            path: case.path.as_ptr(),
            keyexpr: c"large/message".as_ptr(),
        };
        let mut out: *mut c_char = core::ptr::null_mut();
        // SAFETY: every string is a live C string, `question` and `out` are live
        // locals, and the handle is this value's.
        let rc = unsafe {
            wz_dissect_live_field_values_asked(
                self.0,
                case.declarations.as_ptr(),
                selector.as_ptr(),
                &question,
                1,
                limit,
                0,
                0,
                &mut out,
            )
        };
        assert_eq!(rc, WZ_DISSECT_OK);
        // SAFETY: the door answered with a C string of its own, given back once
        // after it was copied.
        let text = unsafe { CStr::from_ptr(out) }
            .to_str()
            .expect("the document is UTF-8")
            .to_string();
        unsafe { wz_dissect_string_free(out) };
        text
    }

    /// What the memory document counts for the buffer payloads are put together in.
    fn payload_room(&self) -> usize {
        let mut out: *mut c_char = core::ptr::null_mut();
        // SAFETY: the handle is this value's and `out` a live local.
        let rc = unsafe { wz_dissect_live_memory(self.0, &mut out) };
        assert_eq!(rc, WZ_DISSECT_OK);
        // SAFETY: the door answered with a C string of its own, given back once
        // after it was copied.
        let text = unsafe { CStr::from_ptr(out) }
            .to_str()
            .expect("the document is UTF-8")
            .to_string();
        unsafe { wz_dissect_string_free(out) };
        let (_, after) = text
            .split_once("\"payload_room\":")
            .expect("the document names the buffer");
        let digits = after.find(|c: char| !c.is_ascii_digit()).expect("a number");
        after[..digits].parse().expect("a number")
    }

    /// The length of the row facts document of every row, its values within
    /// `limit`, written into `room`.
    fn row_facts(&self, case: &Case, limit: u64, room: &mut [u8]) -> usize {
        let mut length = 0;
        // SAFETY: the handle is this value's, no selector is given, and `room` and
        // `length` are live for the call.
        let rc = unsafe {
            wz_dissect_live_row_facts_limited(
                self.0,
                core::ptr::null(),
                0,
                case.declarations.as_ptr(),
                0,
                0,
                0,
                limit,
                room.as_mut_ptr(),
                room.len(),
                &mut length,
            )
        };
        assert_eq!(rc, WZ_DISSECT_OK);
        length
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `of` and is closed once.
        unsafe { wz_dissect_live_close(self.0) };
    }
}

/// What each call asks for over `tap`, by name, in the order a consumer makes
/// them: each door's first call, which walks every row, and its next, which reads
/// on from what the handle kept.
fn calls(tap: &Tap, case: &Case, limit: u64, room: &mut [u8]) -> Vec<(&'static str, usize)> {
    let mut found = Vec::new();
    for (name, selector) in [
        ("values", c""),
        ("values again", c""),
        (
            "values of a selector",
            c"bytes > 100 and key == large/message",
        ),
    ] {
        let mut document = String::new();
        let took = asked(|| document = tap.values(case, selector, limit));
        found.push((name, took));
        assert_eq!(
            document.matches("\"state\":\"decoded\"").count(),
            MESSAGES,
            "{name}: {}",
            &document[..document.len().min(2_000)]
        );
        assert_eq!(
            document.matches("\"cut\":true").count(),
            if limit == 0 { 0 } else { MESSAGES },
            "{name}"
        );
    }
    for name in ["row facts", "row facts again"] {
        let mut length = 0;
        let took = asked(|| length = tap.row_facts(case, limit, room));
        found.push((name, took));
        assert!(length > 0 && length <= room.len(), "{name}: {length}");
    }
    found
}

#[test]
fn the_first_bytes_of_a_large_value_cost_what_those_of_a_small_one_do() {
    let mut room = vec![0u8; 4 * MESSAGES * LARGE];
    for case in &CASES {
        let of = |length: usize, piece: usize| {
            let payload = (case.payload)(length);
            let file = message_stream_capture_in_pieces(MESSAGES, &payload, piece);
            let units = wz_capture::pcap::parse(&file).expect("a capture").packets;
            (Tap::of(&file), units.len())
        };
        let (large, rows_of_large) = of(LARGE, LARGEST_PIECE);
        let (small, rows_of_small) = of(SMALL, SMALL_PIECE);
        assert_eq!(rows_of_large, rows_of_small, "as many rows to walk");
        let of_large = calls(&large, case, FIRST, &mut room);
        let of_small = calls(&small, case, FIRST, &mut room);
        // The buffer's length, once: the first call takes it and it stays.
        let room_of = |length: usize| match case.goes_over_all {
            true => (case.payload)(length).len(),
            false => 0,
        };
        assert_eq!(
            large.payload_room(),
            room_of(LARGE),
            "{:?}",
            case.declarations
        );
        assert_eq!(
            small.payload_room(),
            room_of(SMALL),
            "{:?}",
            case.declarations
        );
        let mut buffer = room_of(LARGE) - room_of(SMALL);
        for ((name, large), (_, small)) in of_large.iter().zip(&of_small) {
            println!("{:?} {name}: {large} against {small}", case.declarations);
            assert!(
                *large < small + LARGEST_PIECE + buffer,
                "{:?}, {name}: {large} bytes asked for over payloads of {LARGE}, and {small} \
                 over ones of {SMALL}",
                case.declarations
            );
            buffer = 0;
        }
        for (name, whole) in calls(&large, case, 0, &mut room) {
            println!("{:?} {name}, no limit: {whole}", case.declarations);
            assert!(
                whole > MESSAGES * LARGE,
                "{:?}, {name}: {whole} bytes asked for to hand over {MESSAGES} values of {LARGE}",
                case.declarations
            );
        }
    }
}

/// The buffer is taken when a payload is first put together in it, and goes with
/// the containers a consumer releases.
#[test]
fn the_buffer_is_taken_when_needed_and_let_go_of_with_a_released_container() {
    let json = CASES
        .iter()
        .find(|case| case.declarations == c"large/**=json")
        .expect("the JSON case");
    let payload = (json.payload)(3 * SMALL_PIECE);
    let file = message_stream_capture_in_pieces(1, &payload, SMALL_PIECE);
    let mut handle: *mut LiveDissection = core::ptr::null_mut();
    // SAFETY: `handle` is a live local.
    let rc = unsafe { wz_dissect_live_open(WZ_DISSECT_LIMITS_LIVE_TAP, &mut handle) };
    assert_eq!(rc, WZ_DISSECT_OK);
    let tap = Tap(handle);
    // SAFETY: the handle is `tap`'s and the bytes are `file`'s.
    let rc = unsafe { wz_dissect_live_follow(tap.0, file.as_ptr(), file.len()) };
    assert_eq!(rc, WZ_DISSECT_OK);
    let mut room = vec![0u8; 1 << 20];
    assert!(tap.row_facts(&CASES[0], FIRST, &mut room) > 0);
    assert_eq!(
        tap.payload_room(),
        0,
        "a text rule puts no payload together"
    );
    assert!(tap.row_facts(json, FIRST, &mut room) > 0);
    assert_eq!(tap.payload_room(), payload.len());
    let (mut first, mut released) = (0, 0);
    // SAFETY: as above, and both numbers are live locals.
    unsafe {
        let rc = wz_dissect_live_follow_next(tap.0, file.as_ptr(), file.len(), &mut first);
        assert_eq!(rc, WZ_DISSECT_OK);
        let rc = wz_dissect_live_release_containers(tap.0, 1, &mut released);
        assert_eq!(rc, WZ_DISSECT_OK);
    }
    assert!(released > 0);
    assert_eq!(tap.payload_room(), 0);
}
