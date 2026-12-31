// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that judge what a program states at the call, before any session reads it: the
//! sender of a segmented message (`zext_segment_*`) splitting messages it is handed, the process's
//! object pools (`zext_object_pool_*`) and a session's region of the program's memory
//! (`zext_config_set_session_region`, `zext_session_region_get_state`, which reads the region's head,
//! and `zext_config_get_session_region_size`),
//! what one link is opened with (`zext_config_set_link_settings`), an encoding's parts
//! and name (`zext_encoding_get_parts`, `zext_encoding_name`), a closed key set
//! (`zext_config_set_key_set`) and the memory the TLS library starts on (`zext_tls_memory_*`), each
//! with what the fuzzer writes.
//!
//! Input: the operations, each a unit behind its two-byte little-endian length whose first byte
//! chooses it and whose rest are its arguments:
//!
//! | op % 8 | operation |
//! |--------|-----------|
//! | 0      | make a segment sender: rollover (one byte), first transfer (eight), the profile and the values (JSON, each to a NUL) |
//! | 1      | split the rest into chunks of `arg` bytes (two), the callback refusing after `arg` pieces (one, 255 for never) |
//! | 2      | the object pools: counts (two bytes each), a size cut (one byte), then reserved from the heap or placed (bit 0 of a byte), read and released |
//! | 3      | a region of 64 bytes past the head, whose head is the next 64 bytes, handed to a config and read back |
//! | 4      | a link statement: width, carrier, stated first number, reserved (one byte each), first number (eight), a size cut (one), then the locator (to the end) |
//! | 5      | an encoding made from the rest, its parts read |
//! | 6      | a key set: counts (one byte each), then the key text, ends, offsets, members and entities, read from the rest |
//! | 7      | TLS memory: placed (`arg` bytes, two) or released (bit 0 of the first byte) |
//!
//! Held beside not crashing: each door answers a code its documentation states, and the one its
//! arguments call for where the documentation names one; a refused making leaves the gravestone
//! and a made one no refusal; a split refused before any piece hands the callback none and uses no
//! transfer number, one that is not hands it the pieces it reports sending, each under the number
//! the sender said came next, and one its callback stopped leaves a refusal; the
//! payload bytes stated for the object pools are taken wherever the counts beside them are, and
//! reported whole once reserved; the pools a call reserves are given back by the release that
//! follows; an encoding's text and schema lengths are zero exactly where their pointers are null,
//! its schema lies in the text it was made from, and its text is one of the library's table; a
//! region's state is read only from a head the library wrote or the head it refused; the size of a
//! config's region is past its head, and is the same whether the config names one; the TLS memory's
//! size grows by its links and is 0 where it is refused.

#![no_main]

use std::ffi::{c_char, c_void};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::encoding_parts::*;
use wz_capi_pico::key_set::*;
use wz_capi_pico::link_settings::*;
use wz_capi_pico::object_pool::*;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE,
    Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use wz_capi_pico::segment_sender::*;
use wz_capi_pico::session_region::*;
use wz_capi_pico::tls_memory::*;
use wz_capi_pico::{
    z_config_default, z_config_drop, z_config_loan, z_config_loan_mut, z_config_move,
    z_encoding_drop, z_encoding_from_substr, z_encoding_loan, z_encoding_move, z_owned_config_t,
    z_owned_encoding_t,
};
use wz_fuzz_pico_ext::{empty_string, stated, take_string, Reader};
use wz_host_test_support::fed_input::units;

/// The most pool memory one input asks for, so an input is not bounded by the host's memory.
const POOL_BYTES: usize = 8 << 20;
/// The most TLS memory one input places.
const TLS_BYTES: usize = 1 << 16;
/// A code no door of the library returns, for a callback that stops a split.
const STOPPED: ZResult = -42;

/// What the split callback is told: how many pieces it takes before it stops, and the pieces.
struct Pieces {
    left: usize,
    seen: usize,
}

unsafe extern "C" fn on_piece(piece: *const u8, len: usize, context: *mut c_void) -> ZResult {
    let pieces = &mut *(context as *mut Pieces);
    assert!(
        !piece.is_null() || len == 0,
        "a piece of {len} bytes at null"
    );
    // The piece is read whole, so a span past what the sender holds is found here.
    let bytes = core::slice::from_raw_parts(piece, len);
    std::hint::black_box(bytes.iter().fold(0u8, |a, b| a ^ b));
    if pieces.left == 0 {
        return STOPPED;
    }
    pieces.left -= 1;
    pieces.seen += 1;
    Z_OK
}

/// Memory aligned to 16 bytes, as the region and the pools ask.
fn aligned(bytes: usize) -> Vec<u128> {
    vec![0u128; bytes.div_ceil(16).max(1)]
}

fuzz_target!(|data: &[u8]| {
    let mut sender: zext_owned_segment_sender_t = unsafe { core::mem::zeroed() };
    let mut tls: Option<Vec<u128>> = None;
    for unit in units(data) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        let mut a = Reader::new(rest);
        match op % 8 {
            0 => make_sender(&mut sender, &mut a),
            1 => split(&sender, &mut a),
            2 => pools(&mut a),
            3 => region(&mut a),
            4 => link_settings(&mut a),
            5 => encoding(a.rest()),
            6 => key_set(&mut a),
            _ => tls_memory(&mut tls, &mut a),
        }
    }
    // SAFETY: the owned sender, dropped twice.
    unsafe {
        zext_segment_sender_drop(zext_segment_sender_move(&mut sender));
        assert!(!zext_internal_segment_sender_check(&sender));
        zext_segment_sender_drop(zext_segment_sender_move(&mut sender));
    }
    // The memory placed for the TLS library is the program's again before it is freed.
    assert_eq!(
        zext_tls_memory_release(),
        if tls.is_some() { Z_OK } else { Z_EINVAL },
        "tls_memory_release at the end"
    );
    drop(tls);
});

fn make_sender(sender: &mut zext_owned_segment_sender_t, a: &mut Reader) {
    let rollover = a.u8() % 3;
    let first = a.u64();
    let profile = a.c_field();
    let values = a.c_field();
    // SAFETY: the owned sender, dropped before it is made again.
    unsafe { zext_segment_sender_drop(zext_segment_sender_move(sender)) };
    let mut refusal = empty_string();
    // SAFETY: every argument is valid for the call; `refusal` is writable.
    let rc = unsafe {
        zext_segment_sender_new(
            sender,
            profile.as_ptr(),
            values.as_ptr(),
            first,
            rollover,
            &mut refusal,
        )
    };
    let why = unsafe { take_string("segment_sender_new", &mut refusal) };
    stated(
        "segment_sender_new",
        rc,
        &[Z_OK, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE],
    );
    let held = unsafe { zext_internal_segment_sender_check(sender) };
    assert_eq!(
        held,
        rc == Z_OK,
        "segment_sender_new: {rc} and a sender held: {held}"
    );
    if rc == Z_OK {
        assert!(
            why.is_empty(),
            "segment_sender_new: a made sender left a refusal: {why}"
        );
    }
    if rc == Z_ERR_CONFIG_INVALID_VALUE {
        assert!(
            why.starts_with("profile") || why.starts_with("values"),
            "segment_sender_new: the refusal names neither the profile nor the values: {why}"
        );
    }
    if rollover > ZEXT_SEGMENT_ROLLOVER_RESTART {
        assert_ne!(
            rc, Z_OK,
            "segment_sender_new: rollover {rollover} was taken"
        );
    }
}

fn split(sender: &zext_owned_segment_sender_t, a: &mut Reader) {
    let chunk = usize::from(a.u16());
    let stop = a.u8();
    let message = a.rest();
    let this = unsafe { zext_segment_sender_loan(sender) };
    let mut next = u64::MAX;
    let counted = unsafe { zext_segment_sender_get_next(this, &mut next) };
    let mut pieces = Pieces {
        left: if stop == 255 {
            usize::MAX
        } else {
            usize::from(stop)
        },
        seen: 0,
    };
    let mut result = zext_segment_result_t::default();
    let mut refusal = empty_string();
    // SAFETY: the sender is live or the gravestone; `message` is readable for its length; the
    // callback's context outlives the call.
    let rc = unsafe {
        zext_segment_sender_split(
            this,
            message.as_ptr(),
            message.len(),
            chunk,
            Some(on_piece),
            &mut pieces as *mut Pieces as *mut c_void,
            &mut result,
            &mut refusal,
        )
    };
    let why = unsafe { take_string("segment_sender_split", &mut refusal) };
    stated(
        "segment_sender_split",
        rc,
        &[Z_OK, Z_EINVAL, Z_ERR_NULL, STOPPED],
    );
    let held = unsafe { zext_internal_segment_sender_check(sender) };
    if !held {
        assert_eq!(rc, Z_ERR_NULL, "segment_sender_split of the gravestone");
        return;
    }
    match rc {
        Z_EINVAL => {
            assert_eq!(
                pieces.seen, 0,
                "a split refused before any piece handed one on"
            );
            assert_eq!(
                result.sent, 0,
                "a split refused before any piece reports one sent"
            );
            let mut after = u64::MAX;
            let still = unsafe { zext_segment_sender_get_next(this, &mut after) };
            assert_eq!(
                (still, after),
                (counted, next),
                "a split refused before any piece used a transfer number ({why})"
            );
        }
        Z_OK | STOPPED => {
            // Every piece sent leaves no refusal; a split its callback stopped leaves one, and the
            // result, held below, says which piece did not go and under which number.
            if rc == Z_OK {
                assert!(
                    why.is_empty(),
                    "a split that sent every piece left a refusal: {why}"
                );
            } else {
                assert!(!why.is_empty(), "a stopped split left no refusal");
            }
            assert!(counted, "a sender with no number left split a message");
            assert_eq!(
                result.transfer, next,
                "the split's number is not the one next() named"
            );
            assert_eq!(
                result.sent, pieces.seen,
                "the split reports {} sent and handed on {}",
                result.sent, pieces.seen
            );
            assert!(
                result.sent <= result.pieces,
                "sent {} of {} pieces",
                result.sent,
                result.pieces
            );
            if rc == Z_OK {
                assert_eq!(
                    result.sent, result.pieces,
                    "a split that answered Z_OK sent {} of {}",
                    result.sent, result.pieces
                );
            } else {
                assert!(
                    result.sent < result.pieces,
                    "a split stopped by its callback sent every piece"
                );
            }
        }
        _ => panic!("segment_sender_split of a live sender answered {rc}"),
    }
}

fn pools(a: &mut Reader) {
    let mut counts: zext_object_pool_counts_t = unsafe { core::mem::zeroed() };
    let size = core::mem::size_of::<zext_object_pool_counts_t>();
    let words = (size - core::mem::size_of::<usize>()) / core::mem::size_of::<usize>();
    // SAFETY: the counts are `words` usizes after the size, as the struct lays them.
    let fields = unsafe {
        core::slice::from_raw_parts_mut(
            (&mut counts as *mut zext_object_pool_counts_t as *mut usize).add(1),
            words,
        )
    };
    for field in fields.iter_mut() {
        *field = usize::from(a.u16() % 64);
    }
    // The fuzzer states a payload arena or none.
    let keep_payload = a.u8() & 1 == 1;
    if !keep_payload {
        counts.payload_bytes = 0;
    }
    counts.struct_size = size.saturating_sub(usize::from(a.u8() % 3) * 8);
    let placed = a.u8() & 1 == 1;

    // Pools the build reserved on first use are given back first: nothing of this input holds one.
    let before = zext_object_pool_release();
    stated("object_pool_release", before, &[Z_OK, Z_EINVAL]);
    let mut bytes = usize::MAX;
    // SAFETY: `counts` and `bytes` are live.
    let rc = unsafe { zext_object_pool_storage_size(&counts, &mut bytes) };
    stated(
        "object_pool_bytes",
        rc,
        &[
            Z_OK,
            Z_EINVAL,
            Z_ERR_CONFIG_INVALID_VALUE,
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
        ],
    );
    if rc != Z_OK {
        assert_eq!(
            bytes, 0,
            "object_pool_bytes refused with {rc} and wrote {bytes} bytes"
        );
    }
    // The payload bytes are the arena's, laid beside the pools of the same counts without it.
    let mut without = 0usize;
    // SAFETY: both are live.
    let bare = unsafe {
        zext_object_pool_storage_size(
            &zext_object_pool_counts_t {
                payload_bytes: 0,
                ..counts
            },
            &mut without,
        )
    };
    if bare == Z_OK {
        assert_eq!(
            rc, Z_OK,
            "object_pool_bytes refused pools it takes with no arena for {} payload bytes",
            counts.payload_bytes
        );
        assert!(
            bytes >= without,
            "object_pool_bytes asked {bytes} bytes with an arena of {} and {without} with none",
            counts.payload_bytes
        );
    }
    if rc != Z_OK || bytes > POOL_BYTES || before != Z_OK {
        read_pools();
        return;
    }
    let mut memory = aligned(bytes);
    let taken = if placed {
        // SAFETY: `memory` holds at least `bytes` aligned bytes, left to the library until the
        // release below.
        let short = unsafe {
            zext_object_pool_place(memory.as_mut_ptr().cast(), bytes.saturating_sub(1), &counts)
        };
        if bytes > 0 {
            assert_eq!(
                short, Z_ERR_SYSTEM_OUT_OF_MEMORY,
                "object_pool_place took a byte less than it asked"
            );
        }
        unsafe { zext_object_pool_place(memory.as_mut_ptr().cast(), bytes, &counts) }
    } else {
        unsafe { zext_object_pool_reserve(&counts) }
    };
    stated(
        "object_pool_reserve",
        taken,
        &[
            Z_OK,
            Z_EINVAL,
            Z_ERR_CONFIG_INVALID_VALUE,
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
        ],
    );
    assert_eq!(
        taken, Z_OK,
        "the pools object_pool_bytes measured at {bytes} bytes were refused"
    );
    read_pools();
    let mut arena: zext_object_pool_kind_t = unsafe { core::mem::zeroed() };
    arena.struct_size = core::mem::size_of::<zext_object_pool_kind_t>();
    // SAFETY: `arena` is live, its size its own.
    let read = unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_PAYLOAD, &mut arena) };
    assert_eq!(
        (read, arena.slots),
        (Z_OK, counts.payload_bytes),
        "the payload arena reserved is not of the bytes stated"
    );
    assert_eq!(
        zext_object_pool_release(),
        Z_OK,
        "object_pool_release of pools nothing holds"
    );
    drop(memory);
}

/// Every class and every kind of the pools, read.
fn read_pools() {
    for class in 0..=ZEXT_OBJECT_POOL_CLASSES {
        let mut out: zext_object_pool_class_t = unsafe { core::mem::zeroed() };
        out.struct_size = core::mem::size_of::<zext_object_pool_class_t>();
        let rc = unsafe { zext_object_pool_get_class(class, &mut out) };
        let wanted = if class < ZEXT_OBJECT_POOL_CLASSES {
            Z_OK
        } else {
            Z_EINVAL
        };
        assert_eq!(rc, wanted, "object_pool_class {class}");
        if rc == Z_OK {
            assert!(
                out.in_use <= out.slots,
                "class {class}: {} in use of {} slots",
                out.in_use,
                out.slots
            );
            assert!(
                out.high_water <= out.slots,
                "class {class}: a high water of {} over {} slots",
                out.high_water,
                out.slots
            );
        }
    }
    for kind in 0..=ZEXT_OBJECT_POOL_KINDS {
        let mut out: zext_object_pool_kind_t = unsafe { core::mem::zeroed() };
        out.struct_size = core::mem::size_of::<zext_object_pool_kind_t>();
        let rc = unsafe { zext_object_pool_get_kind(kind, &mut out) };
        stated(
            "object_pool_kind",
            rc,
            &[Z_OK, Z_EINVAL, ZEXT_ERR_UNSUPPORTED],
        );
        if kind == ZEXT_OBJECT_POOL_KINDS {
            assert_eq!(rc, Z_EINVAL, "object_pool_kind past the last");
        }
        if rc == Z_OK {
            assert!(
                out.in_use <= out.slots,
                "kind {kind}: {} in use of {} slots",
                out.in_use,
                out.slots
            );
        }
    }
}

/// A config of the defaults, or none when the pools have no room for one.
fn config() -> Option<z_owned_config_t> {
    let mut config: z_owned_config_t = unsafe { core::mem::zeroed() };
    // SAFETY: `config` is writable.
    let rc = unsafe { z_config_default(&mut config) };
    stated("z_config_default", rc, &[Z_OK, Z_ERR_SYSTEM_OUT_OF_MEMORY]);
    (rc == Z_OK).then_some(config)
}

fn drop_config(mut config: z_owned_config_t) {
    // SAFETY: an owned config, dropped once.
    unsafe { z_config_drop(z_config_move(&mut config)) };
}

fn region(a: &mut Reader) {
    let head: Vec<u8> = (0..ZEXT_SESSION_REGION_HEAD_BYTES)
        .map(|_| a.u8())
        .collect();
    let zero_head = a.u8() & 1 == 1;
    let len = ZEXT_SESSION_REGION_HEAD_BYTES + usize::from(a.u8()) * 16;
    let mut memory = aligned(len);
    let base = memory.as_mut_ptr().cast::<u8>();
    if !zero_head {
        // SAFETY: `memory` holds at least the head's bytes.
        unsafe { core::ptr::copy_nonoverlapping(head.as_ptr(), base, head.len()) };
    }
    let blank = zero_head || head.iter().all(|&b| b == 0);
    let mut state: zext_session_region_state_t = unsafe { core::mem::zeroed() };
    state.struct_size = core::mem::size_of::<zext_session_region_state_t>();
    // SAFETY: `base` holds the head's bytes; `state` is writable.
    let read = unsafe { zext_session_region_get_state(base.cast(), &mut state) };
    stated("session_region_state", read, &[Z_OK, Z_EINVAL]);
    let Some(mut config) = config() else {
        return;
    };
    // SAFETY: a live config; `memory` outlives the config, which holds no session.
    let rc =
        unsafe { zext_config_set_session_region(z_config_loan_mut(&mut config), base.cast(), len) };
    stated("config_session_region", rc, &[Z_OK, Z_EINVAL]);
    let mut bytes = 1;
    // SAFETY: a live config and a live local.
    let sized = unsafe { zext_config_get_session_region_size(z_config_loan(&config), &mut bytes) };
    stated("config_session_region_size", sized, &[Z_OK]);
    assert!(
        bytes > ZEXT_SESSION_REGION_HEAD_BYTES,
        "config_session_region_size said {bytes}"
    );
    if len == ZEXT_SESSION_REGION_HEAD_BYTES {
        assert_eq!(
            rc, Z_EINVAL,
            "config_session_region took a region no longer than its head"
        );
    } else if blank {
        assert_eq!(
            rc, Z_OK,
            "config_session_region refused a zeroed head over {len} bytes"
        );
    } else if read == Z_EINVAL {
        assert_eq!(
            rc, Z_EINVAL,
            "config_session_region took a head session_region_state refused"
        );
    }
    let mut after: zext_session_region_state_t = unsafe { core::mem::zeroed() };
    after.struct_size = core::mem::size_of::<zext_session_region_state_t>();
    // SAFETY: `base` holds the head's bytes; `after` is writable.
    let again = unsafe { zext_session_region_get_state(base.cast(), &mut after) };
    stated("session_region_state", again, &[Z_OK, Z_EINVAL]);
    // A record the fuzzer forged states what it likes; one the library wrote over a blank head is
    // held to the region it was given.
    if again == Z_OK && blank {
        assert!(
            after.held_bytes <= len,
            "a region of {len} bytes holds {}",
            after.held_bytes
        );
    }
    // The head of a region a byte further on lies 16 bytes past this one's, in bytes left zero.
    let skipped = ZEXT_SESSION_REGION_ALIGN - 1;
    let holds = len > 1 + skipped + ZEXT_SESSION_REGION_HEAD_BYTES;
    if blank && rc == Z_OK && holds {
        // SAFETY: the region is the fuzzer's and no session lies in it; its head is written over.
        unsafe { core::ptr::write_bytes(base, 0, len) };
    }
    // SAFETY: `len - 1` writable bytes; a length that may not hold a head is refused unread.
    let off = unsafe {
        zext_config_set_session_region(z_config_loan_mut(&mut config), base.add(1).cast(), len - 1)
    };
    let taken = if blank && holds {
        &[Z_OK][..]
    } else {
        &[Z_OK, Z_EINVAL][..]
    };
    stated("config_session_region", off, taken);
    if !holds {
        assert_eq!(
            off, Z_EINVAL,
            "config_session_region took a length a head may fill"
        );
    }
    drop_config(config);
    drop(memory);
}

fn link_settings(a: &mut Reader) {
    let mut settings: zext_link_settings_t = unsafe { core::mem::zeroed() };
    settings.struct_size = core::mem::size_of::<zext_link_settings_t>();
    // SAFETY: `settings` is writable for its size.
    unsafe { zext_link_settings_default(&mut settings) };
    settings.sn_resolution = a.u8() % 6;
    settings.carrier = a.u8() % 4;
    settings.initial_sn_stated = a.u8() % 3;
    let reserved = a.u8();
    settings.reserved[0] = if reserved & 1 == 1 { reserved } else { 0 };
    settings.initial_sn = a.u64();
    let cut = usize::from(a.u8() % 4);
    if cut > 0 {
        // A byte short of the whole is a program built before the members at its end, which is
        // taken: the first version ends where `batch_size` begins.
        settings.struct_size = core::mem::offset_of!(zext_link_settings_t, batch_size) - cut;
    }
    let locator = a.c_field();
    let Some(mut config) = config() else {
        return;
    };
    // SAFETY: a live config; the locator is NUL-terminated; `settings` is readable.
    let rc = unsafe {
        zext_config_set_link_settings(z_config_loan_mut(&mut config), locator.as_ptr(), &settings)
    };
    stated(
        "config_link_settings",
        rc,
        &[
            Z_OK,
            Z_EINVAL,
            ZEXT_ERR_UNSUPPORTED,
            Z_EINVAL,
            ZEXT_ERR_POLICY_OFF,
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
        ],
    );
    if cut > 0 {
        assert_eq!(
            rc, Z_EINVAL,
            "config_link_settings took a statement short of its first version"
        );
    } else if locator.as_bytes().is_empty()
        || settings.sn_resolution > ZEXT_SN_RESOLUTION_BITS_64
        || settings.carrier > ZEXT_LINK_CARRIER_PROGRAM
        || settings.initial_sn_stated > 1
        || settings.reserved[0] != 0
    {
        assert_ne!(rc, Z_OK, "config_link_settings took a statement it refuses");
    }
    drop_config(config);
}

fn encoding(text: &[u8]) {
    let mut owned: z_owned_encoding_t = unsafe { core::mem::zeroed() };
    // SAFETY: `text` is readable for its length; `owned` is writable.
    let rc =
        unsafe { z_encoding_from_substr(&mut owned, text.as_ptr().cast::<c_char>(), text.len()) };
    stated(
        "z_encoding_from_substr",
        rc,
        &[Z_OK, Z_EINVAL, Z_ERR_SYSTEM_OUT_OF_MEMORY],
    );
    let mut parts: zext_encoding_parts_t = unsafe { core::mem::zeroed() };
    parts.struct_size = core::mem::size_of::<zext_encoding_parts_t>();
    // SAFETY: the encoding is live or null; `parts` is writable.
    let read = unsafe { zext_encoding_get_parts(z_encoding_loan(&owned), &mut parts) };
    assert_eq!(read, Z_OK, "encoding_parts");
    assert_eq!(
        parts.mime.is_null(),
        parts.mime_len == 0,
        "encoding_parts: a text of {} bytes at {:?}",
        parts.mime_len,
        parts.mime
    );
    assert_eq!(
        parts.schema.is_null(),
        parts.schema_len == 0,
        "encoding_parts: a schema of {} bytes at {:?}",
        parts.schema_len,
        parts.schema
    );
    // A text makes an encoding or none at all, and the door is not to be asked of none.
    if rc == Z_OK {
        // SAFETY: a live encoding.
        let name = unsafe { zext_encoding_name(z_encoding_loan(&owned)) };
        assert_eq!(name, parts.mime, "encoding_name");
        if !name.is_null() {
            // SAFETY: the door states a static C string.
            let named = unsafe { core::ffi::CStr::from_ptr(name) };
            assert_eq!(
                named.count_bytes(),
                parts.mime_len,
                "encoding_name: its end"
            );
        }
    }
    if !parts.mime.is_null() {
        // SAFETY: the door states the text's bytes, static.
        let mime = unsafe { core::slice::from_raw_parts(parts.mime.cast::<u8>(), parts.mime_len) };
        assert!(
            core::str::from_utf8(mime).is_ok(),
            "encoding_parts: a text of the table is not UTF-8"
        );
    }
    if !parts.schema.is_null() {
        // SAFETY: the door states the schema's bytes, valid while the encoding is.
        let schema = unsafe { core::slice::from_raw_parts(parts.schema, parts.schema_len) };
        assert!(
            text.windows(schema.len()).any(|w| w == schema),
            "encoding_parts: a schema of {} bytes that is not in the {} bytes it was made from",
            schema.len(),
            text.len()
        );
    }
    // A struct past the base and short of the whole is an older program's, written as far as it
    // holds; one a byte short of the base is refused.
    let mut short: zext_encoding_parts_t = unsafe { core::mem::zeroed() };
    short.struct_size = core::mem::offset_of!(zext_encoding_parts_t, text_mime) - 1;
    let refused = unsafe { zext_encoding_get_parts(z_encoding_loan(&owned), &mut short) };
    assert_eq!(
        refused, Z_EINVAL,
        "encoding_parts into a struct short of its base"
    );
    // SAFETY: the owned encoding, dropped once.
    unsafe { z_encoding_drop(z_encoding_move(&mut owned)) };
}

fn key_set(a: &mut Reader) {
    let keys = usize::from(a.u8() % 9);
    let offsets = usize::from(a.u8() % 10);
    let members = usize::from(a.u8() % 9);
    let entities = usize::from(a.u8() % 9);
    let nulls = a.u8();
    let text_len = usize::from(a.u8());
    let ends: Vec<u32> = (0..keys)
        .map(|_| u32::from(a.u16() % (text_len as u16 + 2)))
        .collect();
    let offs: Vec<u32> = (0..offsets)
        .map(|_| u32::from(a.u16() % (members as u16 + 2)))
        .collect();
    let mems: Vec<u32> = (0..members)
        .map(|_| u32::from(a.u16() % (entities as u16 + 2)))
        .collect();
    let ents: Vec<zext_key_set_entity_t> = (0..entities)
        .map(|_| zext_key_set_entity_t {
            kind: a.u8() % 6,
            reserved: 0,
            link_set: 0,
            key: u32::from(a.u16() % (keys as u16 + 2)),
        })
        .collect();
    let text: Vec<u8> = (0..text_len).map(|_| a.u8()).collect();
    let pick = |bit: u8, ptr: *const u32| {
        if nulls & bit != 0 {
            core::ptr::null()
        } else {
            ptr
        }
    };
    let set = zext_key_set_t {
        struct_size: core::mem::size_of::<zext_key_set_t>() - usize::from(nulls >> 6) * 8,
        text: if nulls & 1 != 0 {
            core::ptr::null()
        } else {
            text.as_ptr().cast()
        },
        text_len,
        ends: pick(2, ends.as_ptr()),
        key_count: keys,
        offsets: pick(4, offs.as_ptr()),
        offset_count: offsets,
        members: pick(8, mems.as_ptr()),
        member_count: members,
        entities: if nulls & 16 != 0 {
            core::ptr::null()
        } else {
            ents.as_ptr()
        },
        entity_count: entities,
    };
    let Some(mut config) = config() else {
        return;
    };
    // SAFETY: a live config; the arrays are readable for their counts, or null, and outlive the
    // config, which is dropped below.
    let rc = unsafe { zext_config_set_key_set(z_config_loan_mut(&mut config), &set) };
    stated(
        "config_key_set",
        rc,
        &[Z_OK, Z_ERR_NULL, Z_EINVAL, Z_EINVAL],
    );
    if nulls >> 6 != 0 && nulls & 31 == 0 {
        assert_eq!(
            rc, Z_EINVAL,
            "config_key_set took a struct short of its own"
        );
    }
    let back =
        unsafe { zext_config_set_key_set(z_config_loan_mut(&mut config), core::ptr::null()) };
    assert_eq!(back, Z_OK, "config_key_set of no set takes the set back");
    drop_config(config);
}

fn tls_memory(placed: &mut Option<Vec<u128>>, a: &mut Reader) {
    if a.u8() & 1 == 1 {
        assert_eq!(
            zext_tls_memory_release(),
            if placed.is_some() { Z_OK } else { Z_EINVAL },
            "tls_memory_release before any link"
        );
        *placed = None;
        return;
    }
    let links = usize::from(a.u16());
    let mut bytes = 1;
    // SAFETY: `bytes` is a live local.
    let sized = unsafe { zext_tls_memory_storage_size(links, &mut bytes) };
    let code = if links == 0 { Z_EINVAL } else { Z_OK };
    assert_eq!(sized, code, "tls_memory_storage_size of {links} links");
    assert_eq!(
        links == 0,
        bytes == 0,
        "tls_memory_storage_size said {bytes}"
    );
    let len = links.min(TLS_BYTES);
    let mut memory = aligned(len);
    // SAFETY: `memory` holds `len` writable bytes, kept until a release gives them back.
    let rc = unsafe { zext_tls_memory_place(memory.as_mut_ptr().cast(), len) };
    assert_eq!(
        rc,
        if len == 0 || placed.is_some() {
            Z_EINVAL
        } else {
            Z_OK
        },
        "tls_memory_place of {len} bytes before any link"
    );
    if rc == Z_OK {
        *placed = Some(memory);
    }
}
