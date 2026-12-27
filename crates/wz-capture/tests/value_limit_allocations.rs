// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a decoder does for a value it was asked for a few bytes of does not
//! depend on how long the value is.
//!
//! The heap is counted over one read of a payload whose value has 2 KB and one
//! whose value has 2 MB, under the same limit: the same number of allocations and
//! the same number of bytes asked for, in every format that writes a length
//! before its values. A read with no limit is the instrument's control: there the
//! long value costs more than its own length, so an equal count above is a
//! measurement and not a counter that cannot see a copy.
//!
//! Only the allocations of the calling thread are counted.

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use wz_capture::payload::formats::{FormatMap, MessagePaths};
use wz_capture::value_limit::ValueLimit;

/// Counts the allocations made BY THE CURRENT THREAD, and the bytes they ask for.
struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

fn count(bytes: usize) {
    ALLOCATIONS.with(|n| n.set(n.get() + 1));
    ASKED.with(|n| n.set(n.get() + bytes));
}

// SAFETY: every call forwards to `System` unchanged; the only addition is two
// thread-local counter bumps, which neither allocate nor unwind.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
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

/// How many bytes of a value each limited read asks for.
const LIMIT: u64 = 256;
/// Two lengths whose spellings have the same width: the text that states a
/// value's length is as long for both.
const SHORT: usize = 2_000;
const LONG: usize = 2_000_000;

/// The allocations of one read of `payload` by `text`'s rule, and their bytes.
fn cost(text: &str, payload: &[u8], limit: u64) -> (usize, usize) {
    let mut map = FormatMap::new();
    map.declare_all(text).expect("the declarations install");
    let format = map.matching_rule("demo/a").expect("a rule").format;
    let before = (ALLOCATIONS.with(Cell::get), ASKED.with(Cell::get));
    let fields = format
        .decode_within(payload, &MessagePaths::none(), ValueLimit::at_most(limit))
        .expect("the payload reads");
    let after = (ALLOCATIONS.with(Cell::get), ASKED.with(Cell::get));
    assert!(!fields.is_empty());
    (after.0 - before.0, after.1 - before.1)
}

/// A length-delimited protobuf field.
fn proto(number: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![number << 3 | 2];
    let mut len = value.len();
    while len >= 0x80 {
        out.push(len as u8 | 0x80);
        len >>= 7;
    }
    out.push(len as u8);
    out.extend_from_slice(value);
    out
}

fn cbor(major: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![major << 5 | 26];
    out.extend_from_slice(&(value.len() as u32).to_be_bytes());
    out.extend_from_slice(value);
    out
}

fn cdr(value: &[u8]) -> Vec<u8> {
    let mut out = vec![0, 1, 0, 0];
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value);
    out
}

fn schema(name: &str, text: &str, rule: &str) -> String {
    format!("#@{name}=\"{}\"\ndemo/a={rule}", text.replace('"', "\\\""))
}

#[test]
fn a_limited_read_costs_the_same_for_a_short_value_and_a_long_one() {
    let message = schema(
        "p.proto",
        "syntax = \"proto3\"; package pkg; message P { bytes b = 1; string s = 2; }",
        "protobuf@pkg.P",
    );
    let ros = |field: &str| schema("demo/msg/M.msg", field, "cdr@demo/msg/M");
    type Written = fn(&[u8]) -> Vec<u8>;
    let cases: [(&str, String, Written); 7] = [
        ("protobuf bytes", message.clone(), |v| proto(1, v)),
        ("protobuf string", message, |v| proto(2, v)),
        ("cbor bytes", "demo/a=cbor".into(), |v| cbor(2, v)),
        ("cbor text", "demo/a=cbor".into(), |v| cbor(3, v)),
        ("cdr bytes", ros("uint8[] data"), cdr),
        ("cdr string", ros("string data"), |v| {
            let mut ended = v.to_vec();
            ended.push(0);
            cdr(&ended)
        }),
        (
            "described rest",
            "#rec=tail:rest\ndemo/a=rec".into(),
            <[u8]>::to_vec,
        ),
    ];
    for (what, text, written) in cases {
        let short = written(&vec![b'a'; SHORT]);
        let long = written(&vec![b'a'; LONG]);
        let (allocations, asked) = cost(&text, &long, LIMIT);
        let twin = cost(&text, &short, LIMIT);
        assert_eq!(
            allocations, twin.0,
            "{what}: the allocations of a long value"
        );
        // The texts that state the length are three digits longer.
        assert!(
            asked <= twin.1 + 64,
            "{what}: {asked} bytes asked for a long value and {} for a short one",
            twin.1
        );
        let whole = cost(&text, &long, 0).1;
        assert!(whole >= LONG, "{what}: the control sees the copy, {whole}");
    }
}
