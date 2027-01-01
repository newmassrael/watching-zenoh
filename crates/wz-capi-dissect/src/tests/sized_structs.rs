// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The size each public struct of `wz_dissect.h` states first, across the boundary.
//!
//! A struct the library writes into an array of the program's is strided by the first row's
//! `struct_size`; one the library reads is refused under its base and past its struct with a byte
//! set. Every buffer here is raw memory at offsets the header states, so a struct of this build's
//! layout is never what is written to or read from.

use super::*;

const WORD: usize = core::mem::size_of::<usize>();
/// A byte a buffer starts as, so a write shows.
const PAD: u8 = 0xA5;

/// Program memory, 8-aligned.
struct Memory(Vec<u64>, usize);

impl Memory {
    fn new(len: usize) -> Self {
        let mut memory = Memory(vec![0; len.div_ceil(8)], len);
        memory.bytes().fill(PAD);
        memory
    }
    fn at<T>(&mut self) -> *mut T {
        self.0.as_mut_ptr().cast()
    }
    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the vector holds at least `self.1` initialised bytes.
        unsafe { core::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.1) }
    }
    fn word(&mut self, at: usize) -> usize {
        usize::from_ne_bytes(self.bytes()[at..at + WORD].try_into().expect("a word"))
    }
    fn set_word(&mut self, at: usize, value: usize) {
        self.bytes()[at..at + WORD].copy_from_slice(&value.to_ne_bytes());
    }
    fn u64(&mut self, at: usize) -> u64 {
        u64::from_ne_bytes(self.bytes()[at..at + 8].try_into().expect("eight"))
    }
    fn u32(&mut self, at: usize) -> u32 {
        u32::from_ne_bytes(self.bytes()[at..at + 4].try_into().expect("four"))
    }
}

/// What a writing door is held to over an array of rows of `base` bytes, each `check`ed against the
/// row of `rows` of them at a stride longer than this build's struct.
///
/// `door` calls with `cap` rows at `out` and answers the status and the rows written (or, for a door
/// that writes all or none, the rows it had).
fn rows_are_strided(
    base: usize,
    rows: usize,
    mut door: impl FnMut(*mut u8, usize) -> (c_int, usize),
    mut check: impl FnMut(&mut Memory, usize, usize),
) {
    // A stride past the struct: a program compiled with a later header than this library.
    for stride in [base, base + 16] {
        let mut memory = Memory::new(stride * rows + 16);
        memory.set_word(0, stride);
        // The same buffer twice, as a drain loop reuses it: the stride stays the program's.
        for turn in 0..2 {
            let (rc, written) = door(memory.at(), rows);
            assert_eq!(
                (rc, written),
                (WZ_DISSECT_OK, rows),
                "stride {stride}, turn {turn}"
            );
            for row in 0..rows {
                let at = row * stride;
                assert_eq!(memory.word(at), stride, "row {row} states its stride");
                assert!(
                    memory.bytes()[at + base..at + stride]
                        .iter()
                        .all(|b| *b == 0),
                    "row {row}: a field this library has not is absent"
                );
                check(&mut memory, at, row);
            }
            assert!(
                memory.bytes()[stride * rows..].iter().all(|b| *b == PAD),
                "a byte past the program's rows was written"
            );
        }
    }
    for short in [base - 8, 0, base + 4] {
        let mut memory = Memory::new(base * rows + 64);
        memory.set_word(0, short);
        let (rc, written) = door(memory.at(), rows);
        assert_eq!(
            (rc, written),
            (WZ_DISSECT_ERR_INVALID_ARG, 0),
            "struct_size {short}"
        );
        assert!(
            memory.bytes()[WORD..].iter().all(|b| *b == PAD),
            "struct_size {short}: nothing is written"
        );
    }
}

/// An array of `elements`, each `stride` bytes: its size, its words, then zeros.
fn array_of(stride: usize, elements: &[&[usize]]) -> Memory {
    let mut memory = Memory::new(stride * elements.len());
    memory.bytes().fill(0);
    for (index, words) in elements.iter().enumerate() {
        memory.set_word(index * stride, stride);
        for (place, word) in words.iter().enumerate() {
            memory.set_word(index * stride + (1 + place) * WORD, *word);
        }
    }
    memory
}

/// What a reading door is held to over an array of two elements of the words `elements`: taken at
/// the base and past it with zeros, refused short of the base, with a byte past its struct set, and
/// with elements of two sizes.
fn elements_are_strided(elements: [&[usize]; 2], mut door: impl FnMut(*const u8) -> c_int) {
    let base = (1 + elements[0].len()) * WORD;
    for stride in [base, base + 2 * WORD] {
        let mut memory = array_of(stride, &elements);
        assert_eq!(door(memory.at()), WZ_DISSECT_OK, "stride {stride}");
    }
    let mut set = array_of(base + WORD, &elements);
    set.set_word(base + WORD + base, 1);
    assert_eq!(
        door(set.at()),
        WZ_DISSECT_ERR_INVALID_ARG,
        "a byte past this build's struct is set"
    );
    for short in [base - WORD, 0] {
        let mut memory = array_of(base, &elements);
        memory.set_word(0, short);
        assert_eq!(
            door(memory.at()),
            WZ_DISSECT_ERR_INVALID_ARG,
            "struct_size {short}"
        );
    }
    let mut mixed = array_of(base + WORD, &elements);
    mixed.set_word(base + WORD, base);
    assert_eq!(door(mixed.at()), WZ_DISSECT_ERR_INVALID_ARG, "two sizes");
}

fn replayed(file: &[u8]) -> *mut live::LiveDissection {
    let mut handle = core::ptr::null_mut();
    let rc = unsafe {
        wz_dissect_pcap_replay(
            file.as_ptr(),
            file.len(),
            WZ_DISSECT_LIMITS_NONE,
            &mut handle,
        )
    };
    assert_eq!(rc, WZ_DISSECT_OK);
    handle
}

const RECORD: usize = 64;

/// `wz_dissect_live_drain` strides its rows by the first row's size.
#[test]
fn a_drain_strides_its_records_by_the_first_ones_size() {
    let (pcap, _) = wz_capture::fixtures::completed_chain_capture();
    // What the library writes into rows of its own struct, to hold the strided ones against.
    let mut plain = vec![unsafe { core::mem::zeroed::<live::WzDissectRecord>() }; 3];
    plain[0].struct_size = RECORD;
    let handle = replayed(&pcap);
    let mut written = 0;
    let rc = unsafe { wz_dissect_live_drain(handle, plain.as_mut_ptr(), 3, &mut written) };
    assert_eq!((rc, written), (WZ_DISSECT_OK, 3));
    unsafe { wz_dissect_live_close(handle) };
    // Each call drains a handle of its own: a drain hands a record out once.
    rows_are_strided(
        RECORD,
        3,
        |out, cap| {
            let handle = replayed(&pcap);
            let mut written = 0;
            let rc = unsafe { wz_dissect_live_drain(handle, out.cast(), cap, &mut written) };
            unsafe { wz_dissect_live_close(handle) };
            (rc, written)
        },
        |memory, at, row| {
            assert_eq!(memory.u64(at + 8), plain[row].ts_ns, "row {row}: ts_ns");
            assert_eq!(memory.u64(at + 32), plain[row].anchor, "row {row}: anchor");
            assert_eq!(memory.bytes()[at + 63], plain[row].kind, "row {row}: kind");
        },
    );
}

/// A record the program hands back is read as far as its size says.
#[test]
fn a_record_handed_back_is_read_by_its_size() {
    let (pcap, _) = wz_capture::fixtures::completed_chain_capture();
    let handle = replayed(&pcap);
    let mut memory = Memory::new(RECORD * 8);
    memory.set_word(0, RECORD);
    let mut written = 0;
    let rc = unsafe { wz_dissect_live_drain(handle, memory.at(), 8, &mut written) };
    assert_eq!(rc, WZ_DISSECT_OK);
    assert!(written > 0);
    let first: Vec<u8> = memory.bytes()[..RECORD].to_vec();

    let ask = |size: usize, tail: u8| {
        let mut record = Memory::new(RECORD + 16);
        record.bytes().fill(0);
        record.bytes()[..RECORD].copy_from_slice(&first);
        record.set_word(0, size);
        record.bytes()[RECORD] = tail;
        let mut needed = 0;
        let message = unsafe {
            wz_dissect_live_message_bytes(
                handle,
                record.at(),
                core::ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        let joined = unsafe {
            wz_dissect_live_reassembled_bytes(
                handle,
                record.at(),
                core::ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        (message, joined)
    };
    let whole = ask(RECORD, 0);
    // A datagram's bytes are never handed back, so this is the answer of a record that was
    // taken and looked up; a refused one answers INVALID_ARG.
    assert_eq!(whole.0, WZ_DISSECT_ERR_NO_BYTE_SOURCE);
    assert_ne!(whole.1, WZ_DISSECT_ERR_INVALID_ARG);
    assert_eq!(
        ask(RECORD + 16, 0),
        whole,
        "a longer record with a zero tail"
    );
    let refused = (WZ_DISSECT_ERR_INVALID_ARG, WZ_DISSECT_ERR_INVALID_ARG);
    assert_eq!(
        ask(RECORD + 16, 1),
        refused,
        "a byte past this build's struct is set"
    );
    assert_eq!(ask(RECORD - 8, 0), refused, "under the base");
    assert_eq!(ask(0, 0), refused);
    unsafe { wz_dissect_live_close(handle) };
}

fn two_records() -> Vec<u8> {
    wz_capture::pcapng::write_flagged(
        &[(147, 6)],
        &[(0, 1_000, b"first", Some(1)), (0, 2_000, b"second!!", None)],
    )
}

#[test]
fn the_packets_of_a_link_type_are_strided() {
    let file = two_records();
    rows_are_strided(
        56,
        2,
        |out, cap| {
            let (mut needed, mut partial) = (0, 0);
            let rc = unsafe {
                wz_dissect_pcap_packets_of_link_type(
                    file.as_ptr(),
                    file.len(),
                    147,
                    out.cast(),
                    cap,
                    &mut needed,
                    &mut partial,
                )
            };
            (rc, needed)
        },
        |memory, at, row| {
            assert_eq!(memory.u64(at + 8), row as u64, "packet");
            assert_eq!(memory.u64(at + 16), (row as u64 + 1) * 1_000_000, "ts_ns");
            assert_eq!(memory.u32(at + 32), [5, 8][row], "len");
            assert_eq!(memory.bytes()[at + 48], [1, 0][row], "has_flags");
        },
    );
}

fn two_optioned_records(code: u16, value: &[u8]) -> Vec<u8> {
    use wz_capture::pcapng::{write_with_options, ByteOrder, PacketSpec};
    let options = [(code, value)];
    write_with_options(
        ByteOrder::Little,
        &[(147, 6)],
        &[
            PacketSpec {
                interface: 0,
                ticks: 1_000,
                data: b"first",
                options: &options,
            },
            PacketSpec {
                interface: 0,
                ticks: 2_000,
                data: b"second!!",
                options: &options,
            },
        ],
    )
}

#[test]
fn the_custom_options_of_a_link_type_are_strided() {
    use wz_capture::pcapng::{custom_option_value, ByteOrder, OPT_CUSTOM_BINARY_NONCOPYABLE};
    let value = custom_option_value(ByteOrder::Little, 7, b"abcd");
    let file = two_optioned_records(OPT_CUSTOM_BINARY_NONCOPYABLE, &value);
    rows_are_strided(
        48,
        2,
        |out, cap| {
            let (mut needed, mut malformed, mut partial) = (0, 0, 0);
            let rc = unsafe {
                wz_dissect_pcap_custom_options_of_link_type(
                    file.as_ptr(),
                    file.len(),
                    147,
                    out.cast(),
                    cap,
                    &mut needed,
                    &mut malformed,
                    &mut partial,
                )
            };
            (rc, needed)
        },
        |memory, at, row| {
            assert_eq!(memory.u64(at + 8), row as u64, "packet");
            assert_eq!(memory.u32(at + 24), 4, "len");
            assert_eq!(memory.u32(at + 28), 7, "organization");
        },
    );
}

#[test]
fn the_local_options_of_a_link_type_are_strided() {
    let file = two_optioned_records(0x8001, b"abcd");
    rows_are_strided(
        40,
        2,
        |out, cap| {
            let (mut needed, mut malformed, mut partial) = (0, 0, 0);
            let rc = unsafe {
                wz_dissect_pcap_local_options_of_link_type(
                    file.as_ptr(),
                    file.len(),
                    147,
                    out.cast(),
                    cap,
                    &mut needed,
                    &mut malformed,
                    &mut partial,
                )
            };
            (rc, needed)
        },
        |memory, at, row| {
            assert_eq!(memory.u64(at + 8), row as u64, "packet");
            assert_eq!(memory.u32(at + 24), 4, "len");
        },
    );
}

/// The summary is one struct: written as far as the program's size, which comes back as the bytes
/// written, and refused untouched under the base.
#[test]
fn the_selected_packets_summary_is_written_by_its_size() {
    const SUMMARY: usize = 88;
    let (pcap, _) = wz_capture::fixtures::completed_chain_capture();
    let handle = replayed(&pcap);
    let ask = |size: usize| {
        let mut memory = Memory::new(SUMMARY + 16);
        memory.set_word(0, size);
        let mut needed = 0;
        let rc = unsafe {
            wz_dissect_live_selected_packets(
                handle,
                c"".as_ptr(),
                WZ_DISSECT_SELECTED_ROWS_ONLY,
                core::ptr::null_mut(),
                0,
                &mut needed,
                memory.at(),
            )
        };
        (rc, memory)
    };
    for size in [SUMMARY, SUMMARY + 16] {
        let (rc, mut memory) = ask(size);
        assert_eq!(rc, WZ_DISSECT_OK, "struct_size {size}");
        assert_eq!(memory.word(0), SUMMARY, "the bytes written");
        assert!(memory.u64(32) > 0, "rows_unjudged");
        assert!(
            memory.bytes()[SUMMARY..].iter().all(|b| *b == PAD),
            "the bytes past this build's struct are the program's"
        );
    }
    for short in [SUMMARY - 8, 0] {
        let (rc, mut memory) = ask(short);
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG, "struct_size {short}");
        assert!(
            memory.bytes()[WORD..].iter().all(|b| *b == PAD),
            "nothing written"
        );
    }
    unsafe { wz_dissect_live_close(handle) };
}

const SCHEMA: &str = r#"syntax = "proto3";
message M { bytes a = 1; bytes b = 2; }
"#;

/// The words of a `wz_dissect_proto_file` after its size.
fn file_words() -> [usize; 3] {
    [
        c"m.proto".as_ptr() as usize,
        SCHEMA.as_ptr() as usize,
        SCHEMA.len(),
    ]
}

fn open_schema(files: *const u8, count: usize) -> (c_int, *mut WzDissectProtoSchema) {
    let mut schema = core::ptr::null_mut();
    let mut refusal = core::ptr::null_mut();
    let rc =
        unsafe { wz_dissect_proto_schema_open(files.cast(), count, 0, &mut schema, &mut refusal) };
    assert!(refusal.is_null(), "the schema reads");
    (rc, schema)
}

#[test]
fn proto_files_are_strided() {
    let file = file_words();
    let other = [c"o.proto".as_ptr() as usize, SCHEMA.as_ptr() as usize, 0];
    elements_are_strided([&file, &other], |files| {
        let (rc, schema) = open_schema(files, 2);
        unsafe { wz_dissect_proto_schema_close(schema) };
        rc
    });
}

#[test]
fn proto_bindings_are_strided() {
    let mut files = array_of(4 * WORD, &[&file_words()]);
    let one = [c"demo/a".as_ptr() as usize, c"M".as_ptr() as usize];
    let two = [c"demo/b".as_ptr() as usize, c"M".as_ptr() as usize];
    elements_are_strided([&one, &two], |bindings| {
        let mut out = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_declarations_from_proto(bindings.cast(), 2, files.at(), 1, 0, &mut out)
        };
        if rc == WZ_DISSECT_OK {
            let text = unsafe { std::ffi::CStr::from_ptr(out) }
                .to_str()
                .expect("UTF-8");
            assert!(text.contains("demo/a") && text.contains("demo/b"), "{text}");
            unsafe { wz_dissect_string_free(out) };
        }
        rc
    });
}

#[test]
fn lent_bytes_are_strided() {
    let mut files = array_of(4 * WORD, &[&file_words()]);
    let (rc, schema) = open_schema(files.at(), 1);
    assert_eq!(rc, WZ_DISSECT_OK);
    let one = [b"x".as_ptr() as usize, 1];
    let two = [b"yz".as_ptr() as usize, 2];
    elements_are_strided([&one, &two], |lent| {
        let (mut plan, mut refusal, mut length) = (core::ptr::null_mut(), core::ptr::null_mut(), 0);
        let rc = unsafe {
            wz_dissect_proto_plan_make(
                schema,
                c"M".as_ptr(),
                c"{\"a\":{\"@lent\":0},\"b\":{\"@lent\":1}}".as_ptr(),
                lent.cast(),
                2,
                &mut plan,
                &mut length,
                &mut refusal,
            )
        };
        if rc == WZ_DISSECT_OK {
            assert!(refusal.is_null());
            let mut out = [0u8; 7];
            let mut needed = 0;
            let rc = unsafe {
                wz_dissect_proto_plan_write(plan, out.as_mut_ptr(), out.len(), &mut needed)
            };
            assert_eq!(
                (rc, needed, &out),
                (WZ_DISSECT_OK, 7, b"\x0a\x01x\x12\x02yz")
            );
            unsafe { wz_dissect_proto_plan_close(plan) };
        }
        rc
    });
    unsafe { wz_dissect_proto_schema_close(schema) };
}

#[test]
fn value_questions_are_strided() {
    let (pcap, _) = wz_capture::fixtures::completed_chain_capture();
    let handle = replayed(&pcap);
    let one = [c"1".as_ptr() as usize, 0];
    let two = [c"2".as_ptr() as usize, c"demo/a".as_ptr() as usize];
    elements_are_strided([&one, &two], |questions| {
        let mut out = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_live_field_values_since(
                handle,
                core::ptr::null(),
                core::ptr::null(),
                questions.cast(),
                2,
                0,
                0,
                0,
                &mut out,
            )
        };
        if rc == WZ_DISSECT_OK {
            unsafe { wz_dissect_string_free(out) };
        }
        rc
    });
    unsafe { wz_dissect_live_close(handle) };
}
