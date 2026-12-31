// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a table states and what it is refused for, read of bytes laid out here by a writer of the
//! tests' own; and, in a build that makes tables, that a config written into one is stated again of it.

use core::sync::atomic::{AtomicUsize, Ordering};

use super::door::{state_open, table_at, zext_open_device_t, zext_open_from, zext_open_table_t};
use super::format_1;
use super::frame::{BOUND, FORMAT, HEAD_BYTES, NO_TABLE, OWN_DIGEST};
use super::values::zext_open_value_t;
use crate::abi::{z_loaned_keyexpr_t, z_owned_config_t};
use crate::config::{Z_CONFIG_CONNECT_KEY, Z_CONFIG_MODE_KEY, Z_CONFIG_SESSION_ZID_KEY};
use crate::config_policy::tests::Config;
use crate::open_declared::tests::{counted_closure, subscriber};
use crate::open_declared::{zext_open_options_t, ZEXT_DECLARE_SUBSCRIBER};
use crate::prelude::*;
use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_OK,
};
use crate::session::z_owned_session_t;
use crate::zid::z_id_t;

/// The bytes of a number.
fn word(number: u32) -> Vec<u8> {
    number.to_le_bytes().to_vec()
}

/// `raw` behind its length, padded to a multiple of 4.
fn counted(raw: &[u8]) -> Vec<u8> {
    let mut bytes = word(u32::try_from(raw.len()).expect("a short field"));
    bytes.extend_from_slice(raw);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

fn text(text: &str) -> Vec<u8> {
    counted(text.as_bytes())
}

/// A row, or a part's body of rows.
fn joined(pieces: &[Vec<u8>]) -> Vec<u8> {
    counted(&pieces.concat())
}

/// The part `number` of `rows`, marked as one that may not be passed over.
fn part(number: u32, rows: &[Vec<u8>]) -> Vec<u8> {
    [word(number | 1 << 16), joined(rows)].concat()
}

/// A table of `parts`, its head stating `format`, `digest` and `flags`, at a multiple of 4.
fn table_as(format: u32, digest: [u8; 32], flags: u32, parts: &[Vec<u8>]) -> Vec<u32> {
    let parts = parts.concat();
    let len = u32::try_from(HEAD_BYTES + parts.len()).expect("a short table");
    let head = [
        word(56),
        word(0),
        word(format),
        word(len),
        word(flags),
        digest.to_vec(),
        word(0),
    ]
    .concat();
    assert_eq!(head.len(), HEAD_BYTES);
    words([head, parts].concat())
}

/// The words of the head `table_as` writes.
const SIZE: usize = 0;
const SIZE_PAST: usize = 1;
const LAYOUT: usize = 2;
const LEN: usize = 3;
const FLAGS: usize = 4;
const RESERVED: usize = 13;

fn table(parts: &[Vec<u8>]) -> Vec<u32> {
    table_as(1, OWN_DIGEST, 0, parts)
}

/// `bytes`, a multiple of 4 of them, at a multiple of 4.
fn words(bytes: Vec<u8>) -> Vec<u32> {
    let (words, left) = bytes.as_chunks::<4>();
    assert!(left.is_empty());
    words.iter().map(|word| u32::from_ne_bytes(*word)).collect()
}

fn bytes_of(table: &[u32]) -> Vec<u8> {
    table.iter().flat_map(|word| word.to_ne_bytes()).collect()
}

/// The stored tables, each of the layout one library wrote.
const KEPT: [(u32, &[u32]); 1] = [(1, &format_1::TABLE)];

fn value(name: &'static core::ffi::CStr, text: &[u8]) -> zext_open_value_t {
    zext_open_value_t {
        name: name.as_ptr(),
        data: text.as_ptr().cast(),
        len: text.len(),
    }
}

/// A device that brings `values`.
fn bringing(values: &[zext_open_value_t]) -> zext_open_device_t {
    zext_open_device_t {
        values: values.as_ptr(),
        value_count: values.len(),
        ..zext_open_device_t::NOTHING
    }
}

/// The config `table` and `device` state, or the code they are refused with. The table outlives what
/// a test reads of the config.
fn stated(table: &[u32], device: &zext_open_device_t) -> Result<Config, ZResult> {
    let mut config = Config(z_owned_config_t::null_value());
    // SAFETY: as many bytes, which outlive the config's use; what the device points to is the test's.
    unsafe {
        state_open(
            &mut config.0,
            table.as_ptr().cast(),
            core::mem::size_of_val(table),
            device,
        )
    }?;
    Ok(config)
}

/// The code a table of `parts` is refused with.
fn refusal(parts: &[Vec<u8>]) -> ZResult {
    stated(&table(parts), &zext_open_device_t::NOTHING)
        .err()
        .expect("a table that is refused")
}

/// A row of `Z_CONFIG_*`.
fn key(key: u8, value: &str) -> Vec<u8> {
    joined(&[word(key.into()), text(value)])
}

/// Every layout this library reads has a table kept of it, and each opens with what its maker stated.
/// Turned red by a layout moved with no table kept of the one before, and by a change that reads one of
/// an earlier library otherwise.
#[test]
fn a_table_of_every_layout_there_was_is_read_as_its_maker_stated_it() {
    assert!(KEPT.iter().map(|(format, _)| *format).eq(1..=FORMAT));
    let router = [value(c"router", b"192.0.2.1")];
    for (format, table) in KEPT {
        assert_eq!(table[LAYOUT].to_le_bytes(), format.to_le_bytes());
        let config = stated(table, &bringing(&router)).expect("a table of an earlier library");
        let state = config.state();
        assert_eq!(state.get(Z_CONFIG_MODE_KEY), Some("client"));
        assert_eq!(state.get(Z_CONFIG_CONNECT_KEY), Some("tcp/192.0.2.1:7447"));
        assert_eq!(
            state.get(crate::config::MULTICAST_SCOUTING_KEY),
            Some("false")
        );
        let policies = &state.policies;
        assert_eq!(policies.document_owned_address(), Some([192, 0, 2, 7]));
        assert_eq!(policies.document_waits().before_drop_us, Some(500_000));
        assert_eq!(policies.document_waits().before_close_us, None);
    }
}

/// Every length a table is cut to is refused, by the open that is told it and whether its head says the
/// whole length or the cut one, but where the cut falls between two parts, which is a table of the parts before it. Turned red by a
/// length read past what is there.
#[test]
fn a_table_cut_short_is_refused() {
    let whole = bytes_of(&format_1::TABLE);
    let mut ends = Vec::from([HEAD_BYTES]);
    while let Some(len) = ends.last().and_then(|at| whole.get(at + 4..at + 8)) {
        let len = u32::from_le_bytes(len.try_into().expect("four bytes")) as usize;
        ends.push(ends[ends.len() - 1] + 8 + len);
    }
    assert_eq!(ends.last(), Some(&whole.len()));
    let router = [value(c"router", b"192.0.2.1")];
    for cut in (0..whole.len()).step_by(4) {
        let mut bytes = whole[..cut].to_vec();
        let short = stated(&words(bytes.clone()), &bringing(&router)).err();
        assert_eq!(short, Some(NO_TABLE), "{cut}");
        if cut < HEAD_BYTES {
            continue;
        }
        bytes[4 * LEN..4 * LEN + 4].copy_from_slice(&word(cut as u32));
        let read = stated(&words(bytes), &bringing(&router)).map(drop);
        let between = ends.contains(&cut);
        match read {
            // The part that names the value is there or it is not.
            Ok(()) => assert!(between, "{cut}"),
            Err(code) if between => assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE, "{cut}"),
            Err(code) => assert_eq!(code, NO_TABLE, "{cut}"),
        }
    }
}

/// A length that is not the table's is refused with no byte past it read, one no object has among
/// them. Turned red by a table read as far as its head says.
#[test]
fn a_length_that_is_not_the_tables_is_refused() {
    let whole = core::mem::size_of_val(&format_1::TABLE);
    let read = |len: usize| {
        // SAFETY: as many bytes of a table, or fewer. The length no object has is refused unread, and
        // so is every other for what it is.
        unsafe { table_at(format_1::TABLE.as_ptr().cast(), len) }.err()
    };
    assert_eq!(read(whole), None, "CONTROL");
    for len in [
        0,
        1,
        4,
        15,
        HEAD_BYTES - 1,
        HEAD_BYTES,
        whole - 4,
        whole - 1,
    ] {
        assert_eq!(read(len), Some(NO_TABLE), "{len}");
    }
    assert_eq!(read(usize::MAX), Some(NO_TABLE));
    assert_eq!(read(usize::MAX - 3), Some(NO_TABLE));
    let mut longer = format_1::TABLE.to_vec();
    longer.push(0);
    let read = stated(&longer, &bringing(&[value(c"router", b"192.0.2.1")]));
    assert_eq!(read.err(), Some(NO_TABLE), "a word past the table");
}

/// A head that is none, one at no multiple of 4 and one of a later library are each refused by the
/// code the header names, before anything of the table is read. Turned red by a later layout read as
/// this one's, or by an address taken as it is.
#[test]
fn a_head_this_library_does_not_read_is_refused() {
    let read = |table: &[u32]| stated(table, &zext_open_device_t::NOTHING).err();
    let with = |at: usize, number: u32| {
        let mut table = table(&[]);
        table[at] = number.to_le();
        table
    };
    assert_eq!(
        read(&table(&[])),
        None,
        "CONTROL: a table that states nothing"
    );
    assert_eq!(read(&with(LAYOUT, 0)), Some(Z_EINVAL), "the layout 0");
    assert_eq!(read(&with(LAYOUT, FORMAT + 1)), Some(ZEXT_ERR_UNSUPPORTED));
    assert_eq!(
        read(&with(SIZE, 52)),
        Some(Z_EINVAL),
        "a head short of this one"
    );
    assert_eq!(
        read(&with(SIZE, 54)),
        Some(Z_EINVAL),
        "a head of no whole words"
    );
    assert_eq!(
        read(&with(SIZE, 60)),
        Some(Z_EINVAL),
        "no room for the head"
    );
    for (at, says) in [
        (SIZE_PAST, "the bytes the size leaves on a 32-bit target"),
        (FLAGS, "a flag"),
        (RESERVED, "a reserved byte"),
    ] {
        assert_eq!(
            read(&with(at, 1 << 7)),
            Some(ZEXT_ERR_UNSUPPORTED),
            "{says}"
        );
    }
    // A later head, longer: what it says past this one's is none or is refused.
    for (more, answer) in [(0, None), (1, Some(ZEXT_ERR_UNSUPPORTED))] {
        let mut longer = table(&[]);
        longer.push(more);
        longer[SIZE] = 60u32.to_le();
        longer[LEN] = 60u32.to_le();
        assert_eq!(read(&longer), answer);
    }
    let shifted = words([[0; 2].as_slice(), &bytes_of(&table(&[])), &[0; 2]].concat());
    let at = shifted.as_ptr().cast::<u8>().wrapping_add(2);
    // SAFETY: the bytes of a table, at no multiple of 4.
    let read = unsafe { table_at(at.cast(), HEAD_BYTES) };
    assert_eq!(read.err(), Some(Z_EINVAL));
}

/// A part of a later library is refused where it is marked so and passed over where it is not, and a
/// field added to a row is refused unless it says nothing. Two parts of one number, and parts out of
/// their order, are no table. Turned red by a mark that is not read.
#[test]
fn what_a_later_library_states_is_refused_unless_it_says_it_may_be_passed_over() {
    let read = |parts: &[Vec<u8>]| stated(&table(parts), &zext_open_device_t::NOTHING).err();
    let mode = || part(4, &[key(Z_CONFIG_MODE_KEY, "client")]);
    let later = |mark: u32| [word(900 | mark), joined(&[word(7)])].concat();
    assert_eq!(read(&[mode(), later(1 << 16)]), Some(ZEXT_ERR_UNSUPPORTED));
    assert_eq!(read(&[mode(), later(0)]), None);
    let longer = |more: u32| joined(&[word(Z_CONFIG_MODE_KEY.into()), text("client"), word(more)]);
    assert_eq!(read(&[part(4, &[longer(0)])]), None);
    assert_eq!(read(&[part(4, &[longer(1)])]), Some(ZEXT_ERR_UNSUPPORTED));
    assert_eq!(read(&[mode(), mode()]), Some(NO_TABLE));
    assert_eq!(read(&[later(0), mode()]), Some(NO_TABLE));
}

/// Each name and number this library has nothing for is refused as what it does not have, and not as a
/// table that is none. Turned red by one passed over: the session would be another than was stated.
#[test]
fn a_name_this_library_does_not_have_is_refused() {
    let named = |names: &[&str]| names.iter().map(|name| text(name)).collect::<Vec<_>>();
    for (number, row) in [
        (1, named(&["no-such-profile"])),
        (2, named(&["no-such-policy", "on"])),
        (2, named(&["send-without-link", "no-such-value"])),
        (
            3,
            [text("NO_SUCH_LIMIT"), word(0), word(1), word(0)].to_vec(),
        ),
        (5, named(&["no-such-transport"])),
        (6, [counted(&[0x20; 16])].to_vec()),
        (7, [word(9), word(1), word(0)].to_vec()),
        (9, [word(1), text("no-such-guard")].to_vec()),
        (9, [word(9), text("access_control")].to_vec()),
    ] {
        let refused = refusal(&[part(number, &[joined(&row)])]);
        assert_eq!(refused, ZEXT_ERR_UNSUPPORTED, "the part {number}");
    }
    // An address of a length no node's has, and one no node may have.
    for (address, code) in [
        ([1u8, 2, 3].as_slice(), NO_TABLE),
        (&[0; 4], Z_ERR_CONFIG_INVALID_VALUE),
    ] {
        let row = joined(&[counted(address)]);
        assert_eq!(refusal(&[part(6, &[row])]), code);
    }
    assert_eq!(
        refusal(&[part(4, &[joined(&[word(256), text("client")])])]),
        NO_TABLE,
        "a key past a config's"
    );
}

/// A table bound to its maker's build is opened by that build alone, and one that is not by any.
/// Turned red by a digest that refuses a table which asks no such thing.
#[test]
fn a_bound_table_is_opened_by_its_makers_build_alone() {
    let mut other = OWN_DIGEST;
    other[31] ^= 1;
    for (digest, flags, answer) in [
        (OWN_DIGEST, BOUND, None),
        (OWN_DIGEST, 0, None),
        (other, 0, None),
        (other, BOUND, Some(ZEXT_ERR_UNSUPPORTED)),
    ] {
        let table = table_as(1, digest, flags, &[]);
        assert_eq!(stated(&table, &zext_open_device_t::NOTHING).err(), answer);
    }
}

/// The head holds the digest as the header tells a program to compare it: the bytes in the order
/// `zext_conformance_digest` writes them, two lowercase digits a byte. Turned red by either written in
/// another order.
#[test]
fn a_heads_digest_is_the_text_of_the_conformance_digest() {
    let table = table(&[]);
    // SAFETY: a head, whose every byte is one of its struct's, read at a multiple of 4.
    let head: zext_open_table_t =
        unsafe { table.as_ptr().cast::<zext_open_table_t>().read_unaligned() };
    let hex: String = head
        .digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let told = crate::conformance::CONFORMANCE_DIGEST.to_str();
    assert_eq!(told, Ok(format!("sha256:{hex}").as_str()));
    let sizes = [head.table_format, head.table_size].map(u32::from_le);
    assert_eq!(usize::from_le(head.struct_size), HEAD_BYTES);
    assert_eq!(sizes, [FORMAT, HEAD_BYTES as u32]);
}

/// What the device brings stands where the table names it and over what the table states: a value, the
/// id and the address. What it does not bring is refused, as is a value no text names. Turned red by
/// a config that keeps the table's id, or an id whose bytes are written in another order.
#[test]
fn what_the_device_brings_stands_in_the_config() {
    const ZID: &str = "00112233-4455-6677-8899-aabbccddeeff";
    let table = table(&[
        part(
            4,
            &[
                key(Z_CONFIG_CONNECT_KEY, "tcp/${device:router}:7447"),
                key(
                    Z_CONFIG_SESSION_ZID_KEY,
                    "11111111-1111-1111-1111-111111111111",
                ),
            ],
        ),
        part(6, &[joined(&[counted(&[192, 0, 2, 7])])]),
    ]);
    let router = [value(c"router", b"192.0.2.1")];
    let kept = stated(&table, &bringing(&router)).expect("a value brought");
    assert_eq!(
        kept.state().get(Z_CONFIG_SESSION_ZID_KEY),
        Some("11111111-1111-1111-1111-111111111111"),
        "CONTROL: a device that brings no id"
    );
    let zid = z_id_t {
        id: core::array::from_fn(|at| at as u8 * 0x11),
    };
    let mut address = [0; 16];
    address[..4].copy_from_slice(&[192, 0, 2, 9]);
    let device = zext_open_device_t {
        zid: &zid,
        owned_address: address,
        owned_address_len: 4,
        ..bringing(&router)
    };
    let config = stated(&table, &device).expect("a device that brings all");
    let state = config.state();
    assert_eq!(state.get(Z_CONFIG_SESSION_ZID_KEY), Some(ZID));
    assert_eq!(
        state.policies.document_owned_address(),
        Some([192, 0, 2, 9])
    );

    let answer = |device: zext_open_device_t| stated(&table, &device).err();
    let refused = Some(Z_ERR_CONFIG_INVALID_VALUE);
    assert_eq!(answer(zext_open_device_t::NOTHING), refused, "none brought");
    let two = [router[0], value(c"router2", b"192.0.2.2")];
    assert_eq!(answer(bringing(&two)), refused, "one no text names");
    assert_eq!(
        answer(bringing(&[router[0]; 2])),
        refused,
        "one brought twice"
    );
    for (len, code) in [(16, ZEXT_ERR_UNSUPPORTED), (5, Z_EINVAL), (17, Z_EINVAL)] {
        let device = zext_open_device_t {
            owned_address_len: len,
            ..bringing(&router)
        };
        assert_eq!(answer(device), Some(code), "an address of {len} bytes");
    }
    for at in 0..core::mem::size_of::<usize>() - 1 {
        let mut reserved = bringing(&router);
        reserved.reserved[at] = 1;
        assert_eq!(answer(reserved), Some(ZEXT_ERR_UNSUPPORTED), "{at}");
    }
}

/// The device's values are read during the call alone: a program that wipes them once it returned
/// leaves the config what it was. Turned red by a config that keeps a pointer into them.
#[test]
fn a_value_wiped_after_the_call_stands_in_the_config() {
    let table = table(&[part(4, &[key(Z_CONFIG_CONNECT_KEY, "${device:router}")])]);
    let mut router = *b"tcp/192.0.2.1:7447";
    let mut name = *b"router\0";
    let config = {
        let values = [zext_open_value_t {
            name: name.as_ptr().cast(),
            data: router.as_ptr().cast(),
            len: router.len(),
        }];
        stated(&table, &bringing(&values)).expect("a value brought")
    };
    router.fill(0);
    name.fill(0);
    assert!(router.iter().chain(&name).all(|byte| *byte == 0));
    assert_eq!(
        config.state().get(Z_CONFIG_CONNECT_KEY),
        Some("tcp/192.0.2.1:7447")
    );
}

/// The row of two keys, the second a publisher's (`crate::key_set::tests`).
#[cfg(feature = "key-set-closed")]
fn key_set() -> Vec<u8> {
    let numbered = |numbers: &[u32]| -> Vec<u8> {
        counted(
            &numbers
                .iter()
                .flat_map(|n| n.to_le_bytes())
                .collect::<Vec<_>>(),
        )
    };
    joined(&[
        text("lab/ks/outlab/ks/pub"),
        numbered(&[10, 20]),
        numbered(&[0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1]),
        numbered(&[0]),
        counted(&[
            1,
            0,
            0,
            0,
            0,
            0,
            crate::entity_kind::ZEXT_ENTITY_PUBLISHER,
            0,
        ]),
    ])
}

/// The bytes of one peer's slot.
#[cfg(feature = "peer-slots")]
fn peer_slot() -> Vec<u8> {
    [[0xa1; 16].as_slice(), &[16, 35, 0, 0, 0, 0, 0, 0]].concat()
}

/// The rows a config lends are the table's own bytes, which outlive the session, and no copy: the
/// slots of its peers and the arrays of its key set. Turned red by either copied, which would be
/// memory no reader counts, or by an array found at another place of the row.
#[cfg(all(feature = "peer-slots", feature = "key-set-closed"))]
#[test]
fn a_config_borrows_a_tables_rows_where_they_lie() {
    let peer = peer_slot();
    let table = table(&[
        part(18, &[key_set()]),
        part(19, &[joined(&[counted(&peer)])]),
    ]);
    let config = stated(&table, &zext_open_device_t::NOTHING).expect("both are taken");
    let within = |at: *const u8| table.as_ptr_range().contains(&at.cast());
    let state = config.state();
    let [slot] = state.peer_slots else {
        panic!("one peer's row: {:?}", state.peer_slots);
    };
    assert_eq!((slot.zid, slot.zid_len, slot.slot), ([0xa1; 16], 16, 35));
    assert!(within(core::ptr::from_ref(slot).cast()));
    let (text, ends, _, _, entities) = state.key_set.as_ref().expect("a key set").arrays();
    assert_eq!((text, ends), ("lab/ks/outlab/ks/pub", [10, 20].as_slice()));
    assert!(within(text.as_ptr()) && within(ends.as_ptr().cast()));
    assert!(within(entities.as_ptr().cast()));
    // Rows of no whole row are no table.
    let short = joined(&[counted(&peer[..20])]);
    assert_eq!(refusal(&[part(19, &[short])]), NO_TABLE);
}

/// The door refuses what it may not open with its session left null and lets go of the declarations it
/// was handed, as `zext_open` does of a config it refuses. Turned red by a closure left to the program.
#[test]
fn a_refused_table_leaves_no_session_and_lets_go_of_the_declarations() {
    let key = z_loaned_keyexpr_t::borrowed("demo/ot".as_ptr(), "demo/ot".len());
    let later = table_as(FORMAT + 1, OWN_DIGEST, 0, &[]);
    for (at, code) in [
        (core::ptr::null(), Z_ERR_NULL),
        (later.as_ptr(), ZEXT_ERR_UNSUPPORTED),
    ] {
        let drops = AtomicUsize::new(0);
        let mut closure = counted_closure(&drops);
        // SAFETY: every pointer is to a live value of this frame, of the kind the door reads there.
        unsafe {
            let mut heard: crate::pubsub::z_owned_subscriber_t = core::mem::zeroed();
            let mut declarations = [subscriber(
                ZEXT_DECLARE_SUBSCRIBER,
                &key,
                crate::pubsub::z_closure_sample_move(&mut closure),
                &mut heard,
            )];
            let ext = zext_open_options_t {
                declarations: declarations.as_mut_ptr(),
                count: declarations.len(),
                ..zext_open_options_t::DEFAULT
            };
            let mut session: z_owned_session_t = core::mem::zeroed();
            let table = at.cast::<zext_open_table_t>();
            let none = core::ptr::null();
            let len = core::mem::size_of_val(&*later);
            assert_eq!(
                zext_open_from(&mut session, table, len, none, none.cast(), &ext),
                code
            );
            assert!(!crate::session::z_internal_session_check(&session));
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}

/// A refused open is one failure of the thread's, whether the table is refused or the config it states,
/// and tells the reason the open told. Turned red by a call the open makes that is counted beside it,
/// or by a reason the letting go of what the open was handed forgets.
#[cfg(all(feature = "call-cause", feature = "shared-key-ids"))]
#[test]
fn a_refused_open_from_a_table_is_told_once() {
    use wz_session_core::link::LinkCauseKind;
    let later = table_as(FORMAT + 1, OWN_DIGEST, 0, &[]);
    let form = joined(&[text("key-wire-form"), text("shared")]);
    let without_ids = table(&[part(2, &[form])]);
    for (table, code, kind) in [
        (&later, ZEXT_ERR_UNSUPPORTED, None),
        (&without_ids, Z_EINVAL, Some(LinkCauseKind::Config)),
    ] {
        wz_session_core::write_failure::in_callback(|| {
            let none = core::ptr::null();
            let at = table.as_ptr().cast::<zext_open_table_t>();
            let len = core::mem::size_of_val(table.as_slice());
            // SAFETY: a table of as many bytes, a session of this frame, and a cause of the size it says.
            let cause = unsafe {
                let mut session: z_owned_session_t = core::mem::zeroed();
                let refused = zext_open_from(&mut session, at, len, none, none.cast(), none.cast());
                assert_eq!(refused, code);
                let mut cause: crate::call_cause::zext_call_cause_t = core::mem::zeroed();
                cause.struct_size = core::mem::size_of_val(&cause);
                assert_eq!(crate::call_cause::zext_call_get_cause(&mut cause), Z_OK);
                cause
            };
            assert_eq!((cause.serial, cause.result), (1, code));
            if let Some(kind) = kind {
                assert_eq!(cause.kind, kind.code());
            }
        });
    }
}

/// The device is read as every struct a program sizes. Turned red by a member read past the size the
/// program states.
#[test]
fn a_device_is_read_as_far_as_its_program_sized_it() {
    let table = table(&[]);
    crate::sized_in::the_size_rule_holds::<zext_open_device_t>(
        &zext_open_device_t::NOTHING,
        Z_OK,
        |device| {
            let mut config = Config(z_owned_config_t::null_value());
            // SAFETY: a live table, and a device of the bytes its size says.
            let read =
                unsafe { state_open(&mut config.0, table.as_ptr().cast(), HEAD_BYTES, device) };
            read.err().unwrap_or(Z_OK)
        },
    );
}

/// The options of the open are read as every struct a program sizes, whether the table is one the open
/// takes or refuses: that one's own code is the answer then, whatever the options. No session is asked
/// for, so an open that takes both goes no further. Turned red by options read whole, whatever their
/// size.
#[test]
fn the_options_of_an_open_from_a_table_are_read_as_far_as_their_program_sized_them() {
    let later = table_as(FORMAT + 1, OWN_DIGEST, 0, &[]);
    let from = |table: &[u32], ext: *const zext_open_options_t| {
        let (none, at) = (core::ptr::null(), table.as_ptr().cast());
        let len = core::mem::size_of_val(table);
        // SAFETY: a table of as many bytes, and options of the bytes their size says.
        unsafe { zext_open_from(core::ptr::null_mut(), at, len, none, core::ptr::null(), ext) }
    };
    let taken = table(&[]);
    crate::sized_in::the_size_rule_holds(&zext_open_options_t::DEFAULT, Z_ERR_NULL, |ext| {
        assert_eq!(from(&later, ext), ZEXT_ERR_UNSUPPORTED);
        from(&taken, ext)
    });
}

/// A table that waits for the program's transport is refused by an open that is handed none. Turned
/// red by one opened on the system's sockets.
#[test]
fn a_table_that_waits_for_a_transport_is_refused_without_one() {
    let table = table_as(1, OWN_DIGEST, super::frame::ASKS_TRANSPORT, &[]);
    let refused = stated(&table, &zext_open_device_t::NOTHING).err();
    assert_eq!(refused, Some(Z_ERR_CONFIG_INVALID_VALUE));
}

/// A config made into a table and stated again of it.
#[cfg(feature = "open-table-tool")]
mod made {
    use super::*;
    use crate::config::ConfigState;
    use crate::open_table::door::{
        zext_open_table_from_config, zext_open_table_to_text, ZEXT_OPEN_TABLE_ASKS_VALUES,
        ZEXT_OPEN_TABLE_BOUND,
    };
    use crate::open_table::frame::{Out, Part};
    use crate::open_table::write::{table_of, write_config};

    /// The first word of a head's digest.
    const DIGEST: usize = 5;

    fn table_from(state: &ConfigState) -> Result<Vec<u32>, ZResult> {
        table_of(state, 0).map(words)
    }

    /// The table of what `config` states, whether an open would take it or not.
    fn written(config: &Config) -> Vec<u32> {
        let mut out = Out::new();
        write_config(config.state(), &mut out).expect("a config that states no secret");
        words(out.made(0).expect("the heap has room"))
    }

    /// A config of `document`.
    fn of(document: &str) -> Config {
        let mut config = Config::new();
        assert_eq!(config.document(document), Z_OK, "{document}");
        config
    }

    /// The parts `table` holds, by their numbers.
    fn parts_of(table: &[u32]) -> Vec<u32> {
        let mut at = HEAD_BYTES / 4;
        let mut numbers = Vec::new();
        while let Some(number) = table.get(at) {
            numbers.push(u32::from_le(*number) & 0xffff);
            at += 2 + u32::from_le(table[at + 1]) as usize / 4;
        }
        numbers
    }

    /// `config` written, stated again of its table and written again, the two tables the same: the
    /// config stated again, and the parts its table holds.
    fn again(config: &Config) -> (Config, Vec<u32>, Vec<u32>) {
        let table = written(config);
        let read = stated(&table, &zext_open_device_t::NOTHING).expect("its own table");
        assert_eq!(written(&read), table);
        let parts = parts_of(&table);
        (read, parts, table)
    }

    /// A config that states something of `part`, or none in a build that has no statement of it. A part
    /// of a later layout is stated here before this compiles.
    fn stating(part: Part) -> Option<Config> {
        let of_rows = |rows: Vec<u8>| {
            // A config lends such rows of its table for as long as the program runs.
            let table = table(&[super::part(part as u32, &[rows])]).leak();
            stated(table, &zext_open_device_t::NOTHING).expect("rows lent")
        };
        let settled = |set: &dyn Fn(&mut ConfigState)| {
            let mut config = Config::new();
            set(config.state_mut());
            config
        };
        #[cfg(not(any(feature = "key-set-closed", feature = "peer-slots")))]
        let _ = of_rows;
        #[cfg(feature = "link-settings")]
        let lease = {
            let mut settings = wz_session_core::link_settings::LinkSettings::default();
            assert!(settings.state_numbered(2, 1_000), "a lease");
            settings
        };
        Some(match part {
            Part::Profile => of(&format!(
                r#"{{ zext: {{ profile: "{}" }} }}"#,
                wz_session_core::policy::PROFILES[0].id()
            )),
            Part::Policies => of(r#"{ zext: { policies: { "send-without-link": "refuse" } } }"#),
            Part::Limits => of("{ zext: { limits: { MAX_SUBSCRIPTIONS: 1 } } }"),
            Part::Keys => of(r#"{ mode: "client" }"#),
            Part::Transport => of(r#"{ zext: { transport: "system" } }"#),
            Part::OwnedAddress => of(r#"{ zext: { "owned-address": "192.0.2.7" } }"#),
            Part::Waits => of("{ transport: { link: { tx: { queue: { congestion_control: {
                    drop: { wait_before_drop: 5 } } } } } } }"),
            #[cfg(feature = "gossip")]
            Part::Gossip => of("{ scouting: { gossip: { enabled: false } } }"),
            Part::Protections => of("{ access_control: { enabled: true } }"),
            #[cfg(feature = "shared-key-ids")]
            Part::KeyIds => {
                of(r#"{ zext: { "key-ids": { dictionary: [ { id: 9, key: "lab/one" } ] } } }"#)
            }
            #[cfg(feature = "group-key-form")]
            Part::KeyHolders => of(
                r#"{ zext: { "key-ids": { dictionary: [ { id: 9, key: "lab/one" } ],
                    holders: [ "a1" ] } } }"#,
            ),
            #[cfg(feature = "key-wire-forms")]
            Part::KeyForms => settled(&|state| {
                let ids = &mut state.beside_mut().key_ids;
                ids.links.push((
                    "tcp/192.0.2.8:7447".into(),
                    wz_session_core::policy::KeyWireForm::Literal,
                ));
            }),
            #[cfg(feature = "link-settings")]
            Part::Links => settled(&|state| {
                let links = &mut state.beside_mut().link_settings;
                links.state("tcp/192.0.2.1:7447", lease).expect("a link");
            }),
            #[cfg(feature = "link-settings")]
            Part::Nodes => settled(&|state| {
                let links = &mut state.beside_mut().link_settings;
                links.state_node(&[0xa1; 16], lease).expect("a node");
            }),
            #[cfg(feature = "link-settings")]
            Part::Paths => settled(&|state| {
                let tasks = wz_session_core::link_settings::PathTasks::NONE;
                let links = &mut state.beside_mut().link_settings;
                links
                    .state_path("cell", &["tcp/192.0.2.1:7447"], lease, tasks)
                    .expect("a path");
            }),
            #[cfg(feature = "session-groups")]
            Part::Groups => {
                of(r#"{ zext: { groups: [ { endpoint: "udp/224.0.0.226:7450#iface=lo" } ] } }"#)
            }
            #[cfg(feature = "entity-link-table")]
            Part::LinkSets => of(r#"{ zext: { "link-sets": [ { links: [1] } ] } }"#),
            #[cfg(feature = "key-set-closed")]
            Part::KeySet => of_rows(key_set()),
            #[cfg(feature = "peer-slots")]
            Part::PeerSlots => of_rows(joined(&[counted(&peer_slot())])),
            #[cfg(feature = "config-e2e")]
            Part::E2e => of(&format!(
                "{{ zext: {{ e2e: {{ node: 'dst', catalog: {} }} }} }}",
                crate::config_e2e::SYNTHETIC_CATALOG
            )),
            #[cfg(feature = "config-drive")]
            Part::Drive => settled(&|state| state.drive = crate::drive_mode::Drive::Application),
            #[cfg(feature = "listen-set")]
            Part::ListenShares => of(
                r#"{ mode: "peer", listen: { endpoints: [ "tcp/192.0.2.1:7447" ] },
                    zext: { "listen-entries": [
                        { endpoint: "tcp/192.0.2.1:7447", "accept-pending": 1 } ] } }"#,
            ),
            Part::MadeOfNull => settled(&|state| state.made_of_null = true),
            #[cfg(not(feature = "gossip"))]
            Part::Gossip => return None,
            #[cfg(not(feature = "shared-key-ids"))]
            Part::KeyIds => return None,
            #[cfg(not(feature = "group-key-form"))]
            Part::KeyHolders => return None,
            #[cfg(not(feature = "key-wire-forms"))]
            Part::KeyForms => return None,
            #[cfg(not(feature = "link-settings"))]
            Part::Links | Part::Nodes | Part::Paths => return None,
            #[cfg(not(feature = "session-groups"))]
            Part::Groups => return None,
            #[cfg(not(feature = "entity-link-table"))]
            Part::LinkSets => return None,
            #[cfg(not(feature = "key-set-closed"))]
            Part::KeySet => return None,
            #[cfg(not(feature = "peer-slots"))]
            Part::PeerSlots => return None,
            #[cfg(not(feature = "config-e2e"))]
            Part::E2e => return None,
            #[cfg(not(feature = "config-drive"))]
            Part::Drive => return None,
            #[cfg(not(feature = "listen-set"))]
            Part::ListenShares => return None,
        })
    }

    /// Each part a table may hold is written of a config that states something of it, and read back
    /// into a config that writes the same table. Turned red by a part the writing leaves out, which no
    /// other statement of a config would tell of.
    #[test]
    fn every_part_is_written_of_a_config_that_states_it_and_read_again() {
        for part in Part::ALL {
            let Some(config) = stating(*part) else {
                continue;
            };
            let (_, parts, _) = again(&config);
            assert!(
                parts.contains(&(*part as u32)),
                "{}: {parts:?}",
                part.says()
            );
        }
    }

    /// What a table leaves unsaid is what the library that opens it runs at when nothing is stated, and
    /// what it states stands over that, each policy and each limit. A build of another default reads the
    /// same kept bytes to its own. Turned red by a default of the maker's written into a table, or by a
    /// statement read as unsaid.
    #[test]
    fn what_a_table_leaves_unsaid_is_the_opening_librarys_own() {
        let router = [value(c"router", b"192.0.2.1")];
        let values = |config: &Config| {
            let mut values = Vec::new();
            let told = config.state().policies.each_value(|_, id, value| {
                values.push((id, value.to_string()));
                Ok(())
            });
            told.expect("a text of the heap");
            values
        };
        let unsaid = values(&Config::new());
        for (_, table) in KEPT {
            let read = values(&stated(table, &bringing(&router)).expect("a kept table"));
            assert_eq!(read.len(), unsaid.len());
            for (read, unsaid) in read.iter().zip(&unsaid) {
                match read.0 {
                    "send-without-link" => assert_eq!(read.1, "refuse"),
                    "MAX_SUBSCRIPTIONS" => assert_eq!(read.1, "1"),
                    _ => assert_eq!(read, unsaid),
                }
            }
        }
    }

    /// A config that states nothing is a table of its head alone, so what it leaves unsaid is the
    /// opening library's to say. Turned red by a default written as a statement.
    #[test]
    fn a_config_that_states_nothing_is_a_head() {
        let (read, parts, table) = again(&Config::new());
        assert_eq!((table.len() * 4, parts), (HEAD_BYTES, Vec::new()));
        assert!(!read.state().made_of_null);
        let mut none = Config::new();
        none.state_mut().made_of_null = true;
        let (read, parts, _) = again(&none);
        assert_eq!(parts, [23]);
        assert!(read.state().made_of_null);
    }

    /// The config the kept table of this layout is of makes the same table, but for its maker's
    /// digest. Turned red by a byte written otherwise than the layout says, which every table already
    /// made would be misread by.
    #[test]
    fn the_kept_table_of_this_layout_is_what_its_config_makes() {
        let config = of(
            r#"{ mode: "client", connect: { endpoints: ["tcp/${device:router}:7447"] },
            scouting: { multicast: { enabled: false } },
            transport: { link: { tx: { queue: { congestion_control: {
                drop: { wait_before_drop: 500000 } } } } } },
            zext: { "owned-address": "192.0.2.7", policies: { "send-without-link": "refuse" },
                    limits: { MAX_SUBSCRIPTIONS: 1 } } }"#,
        );
        let table = table_from(config.state()).expect("a config that states no secret");
        let (_, kept) = KEPT[KEPT.len() - 1];
        let past = DIGEST + OWN_DIGEST.len() / 4;
        assert_eq!(table[..DIGEST], kept[..DIGEST]);
        assert_eq!(table[past..], kept[past..]);
        assert_eq!(u32::from_le(table[FLAGS]), ZEXT_OPEN_TABLE_ASKS_VALUES);
        assert_eq!(bytes_of(&table[DIGEST..past]), OWN_DIGEST);
    }

    /// A document leaves an endpoint of its lists and its scouting group's address to the device by
    /// naming a value in it, and is refused for a name that is none and for an endpoint beside one that
    /// no open reads. Turned red by a document whose endpoints are judged before the device filled them
    /// (`crate::config_members`), or by one that takes whatever holds the mark of a name.
    #[test]
    fn a_document_leaves_an_endpoint_to_the_device() {
        let taken = |endpoints: &str, address: &str| {
            Config::new().document(&format!(
                r#"{{ connect: {{ endpoints: [{endpoints}] }}, listen: {{ endpoints: [{endpoints}] }},
                    scouting: {{ multicast: {{ address: "{address}" }} }} }}"#
            ))
        };
        let address = "${device:group}:7446";
        for endpoints in [
            r#""${device:whole}""#,
            r#""tcp/${device:host}:${device:port}""#,
            r#""tcp/192.0.2.1:\u0024{device:port}#iface=${device:iface}""#,
        ] {
            assert_eq!(taken(endpoints, address), Z_OK, "{endpoints}");
        }
        for (endpoints, address) in [
            (r#""tcp/${device:no name}:7447""#, address),
            (r#""tcp/${device:port""#, address),
            (r#""tcp/${device:host}:7447", "nowhere""#, address),
            (r#""tcp/${device:host}:7447""#, "${device:}:7446"),
        ] {
            assert_eq!(
                taken(endpoints, address),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{endpoints}, {address}"
            );
        }
    }

    /// The locators of a key are read in the order the config reads them. Turned red by an order that
    /// is turned about in the writing or in the reading: the open dials the first first.
    #[test]
    fn the_locators_keep_their_order() {
        let config =
            of(r#"{ connect: { endpoints: ["tcp/192.0.2.1:7447", "tcp/192.0.2.2:7447"] } }"#);
        let locators = |config: &Config| -> Vec<String> {
            let values = config.state().values(Z_CONFIG_CONNECT_KEY);
            values.iter().map(ToString::to_string).collect()
        };
        let (read, parts, _) = again(&config);
        assert_eq!(parts, [4]);
        assert_eq!(locators(&read), locators(&config));
        assert_eq!(locators(&read).len(), 2);
    }

    /// Each row a document states of its groups, its links' sets, its key ids, its listen list and its
    /// gossip is stated again as it was. Turned red by a member of a row left out of its table or read
    /// at another place of it.
    #[cfg(all(
        feature = "group-key-form",
        feature = "entity-link-table",
        feature = "session-groups",
        feature = "listen-set",
        feature = "gossip",
        feature = "peer"
    ))]
    #[test]
    fn the_rows_of_a_document_are_stated_again() {
        let config = of(r#"{ mode: "peer",
            listen: { endpoints: [ "tcp/192.0.2.1:7447", "udp/224.0.0.228:7450#iface=lo" ] },
            transport: { link: { tx: { queue: { congestion_control: {
                drop: { wait_before_drop: 5, max_wait_before_drop_fragments: 7 },
                block: { wait_before_close: 9 } } } } } },
            scouting: { gossip: { enabled: true, multihop: false,
                target: { router: ["router"], peer: ["peer", "client"] },
                autoconnect: { peer: ["router", "peer"] },
                autoconnect_strategy: { peer: { to_router: "always", to_peer: "greater-zid" } } } },
            zext: { "key-ids": {
                dictionary: [ { id: 9, key: "lab/one" }, { id: 4, key: "lab/two" } ],
                links: [ { locator: "tcp/192.0.2.8:7447", form: "shared" } ],
                holders: [ "a1" ] },
              "link-sets": [ { links: [1] }, { links: [0, 2] } ],
              groups: [ { id: "cell", endpoint: "udp/224.0.0.226:7450#iface=lo", loopback: "off",
                          members: 8, batch_bytes: 1024 } ] } }"#);
        let (read, parts, _) = again(&config);
        assert_eq!(parts, [4, 7, 8, 10, 11, 12, 16, 17]);
        let (was, is) = (&config.state().policies, &read.state().policies);
        assert_eq!(is.document_waits(), was.document_waits());
        assert_eq!(is.document_waits().drop_fragments_us, Some(7));
        assert_eq!(is.document_gossip(), was.document_gossip());
        assert!(is.document_gossip().multihop == Some(false));
        assert_eq!(is.document_groups(), was.document_groups());
        assert_eq!(is.document_link_sets().len(), 2);
        for (is, was) in is.document_link_sets().iter().zip(was.document_link_sets()) {
            assert_eq!(is.slots, was.slots);
        }
        let listed = |state: &ConfigState| {
            let beside = state.beside().expect("a group beside the listen key");
            beside.listed_groups.clone()
        };
        assert_eq!(listed(read.state()), listed(config.state()));
    }

    /// The statements a program makes of its links by their own doors, each stated again. Turned red by
    /// a member of a link's statement lost between its number and its value.
    #[cfg(feature = "link-settings")]
    #[test]
    fn what_a_link_a_node_and_a_path_state_is_stated_again() {
        use wz_session_core::link_settings::{LinkSettings, PathTasks};
        const LINKS: [&str; 2] = ["tcp/192.0.2.1:7447", "tcp/192.0.2.2:7447"];
        let mut settings = LinkSettings::default();
        assert!(
            settings.state_numbered(2, 1_000),
            "a lease every build states"
        );
        let mut config = Config::new();
        let statements = &mut config.state_mut().beside_mut().link_settings;
        statements.state(LINKS[0], settings).expect("a link");
        statements
            .state_node(&[0xa1; 16], settings)
            .expect("a node");
        statements
            .state_path("cell", &LINKS, settings, PathTasks::NONE)
            .expect("a path");
        let (read, parts, _) = again(&config);
        assert_eq!(parts, [13, 14, 15]);
        let read = &read.state().beside().expect("its statements").link_settings;
        assert!(read.links().eq([(LINKS[0], &settings)]));
        assert!(read.nodes().eq([(&[0xa1; 16], &settings)]));
        let path = read.path("cell").expect("its path");
        assert_eq!(path.members(), LINKS);
        assert_eq!((path.settings(), path.tasks()), (settings, PathTasks::NONE));
    }

    /// `zext/e2e` is stated again of the node's name and the catalog's text. Turned red by a table that
    /// opens its session unprotected.
    #[cfg(feature = "config-e2e")]
    #[test]
    fn a_documents_protection_is_stated_again() {
        let config = of(&format!(
            "{{ zext: {{ e2e: {{ node: 'dst', catalog: {} }} }} }}",
            crate::config_e2e::SYNTHETIC_CATALOG
        ));
        let (read, parts, _) = again(&config);
        assert_eq!(parts, [20]);
        assert!(read.state().policies.document_e2e().is_some());
    }

    /// A guard a document asks for is asked of the table too, under the names of its members, and the
    /// open refuses it as it refuses the document. Turned red by a protection the table drops: its
    /// session would carry what its config says it must not.
    #[test]
    fn a_protection_is_stated_again() {
        let config = of(r#"{ connect: { endpoints: ["tcp/${device:router}:7447"] },
            access_control: { enabled: true },
            transport: { link: { protocols: ["tcp"] } } }"#);
        let table = written(&config);
        let router = [value(c"router", b"192.0.2.1")];
        let read = stated(&table, &bringing(&router)).expect("its own table");
        assert_eq!(parts_of(&table), [4, 9]);
        let protections = |config: &Config| config.state().policies.protections();
        assert_eq!(protections(&read), protections(&config));
        assert_ne!(protections(&read), Default::default());
    }

    /// No table holds a secret: a password, a private key and a value a locator hides are each refused,
    /// and each is taken where it is the device's to bring. Turned red by any of them written.
    #[test]
    fn a_config_that_states_a_secret_makes_no_table() {
        use crate::config::{
            Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
        };
        let locator =
            |value: &str| format!("tcp/192.0.2.1:7447#connect_private_key_base64={value}");
        for (key, secret, brought) in [
            (
                crate::protections::PASSWORD_KEY,
                String::from("s3cret"),
                String::from("${device:password}"),
            ),
            (
                Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
                String::from("QUJD"),
                String::from("${device:key}"),
            ),
            (
                Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
                String::from("QUJD"),
                String::from("${device:key}"),
            ),
            (
                Z_CONFIG_CONNECT_KEY,
                locator("QUJD"),
                locator("${device:key}"),
            ),
            // Beside a value of the device's is still a value of the config's.
            (
                Z_CONFIG_CONNECT_KEY,
                locator("QUJD${device:key}"),
                locator("${device:key}"),
            ),
        ] {
            let table_with = |value: &str| {
                let mut config = Config::new();
                assert_eq!(config.state_mut().insert(key, value), Z_OK);
                table_from(config.state())
            };
            assert_eq!(
                table_with(&secret),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{key:#x}"
            );
            let table = table_with(&brought).expect("a value the device brings");
            assert_eq!(u32::from_le(table[FLAGS]), ZEXT_OPEN_TABLE_ASKS_VALUES);
        }
    }

    /// A config an open refuses makes no table and is refused with the open's code, but for what the
    /// device brings. Turned red by a table every open of which is refused.
    #[test]
    fn a_config_the_open_refuses_makes_no_table() {
        let with = |key, value: &str| {
            let mut config = Config::new();
            assert_eq!(config.state_mut().insert(key, value), Z_OK);
            table_from(config.state()).err()
        };
        assert_eq!(with(Z_CONFIG_SESSION_ZID_KEY, "no id"), Some(Z_EINVAL));
        assert_eq!(with(Z_CONFIG_SESSION_ZID_KEY, "${device:id}"), None);
    }

    /// The door writes a slice of the table's bytes with the flag it is handed, and none for what it
    /// refuses. Turned red by a flag of the config's own taken from the program, or one this library
    /// does not name answered as one it does.
    #[test]
    fn the_maker_answers_with_the_bytes_or_with_none() {
        let mut config = Config::new();
        let mut slice = crate::abi::z_owned_slice_t::null_value();
        let at = config.loaned();
        // SAFETY: a live slice that owns nothing, or null, and a live config, or null.
        unsafe {
            let none = core::ptr::null_mut();
            assert_eq!(zext_open_table_from_config(none, at, 0), Z_ERR_NULL);
            for (config, flags, code) in [
                (core::ptr::null(), 0, Z_ERR_NULL),
                (at.cast_const(), ZEXT_OPEN_TABLE_ASKS_VALUES, Z_EINVAL),
                (at.cast_const(), 1 << 31, ZEXT_ERR_UNSUPPORTED),
            ] {
                assert_eq!(zext_open_table_from_config(&mut slice, config, flags), code);
                assert!(!crate::bytes::z_internal_slice_check(&slice));
            }
            assert_eq!(
                zext_open_table_from_config(&mut slice, at, ZEXT_OPEN_TABLE_BOUND),
                Z_OK
            );
            let loan = crate::bytes::z_slice_loan(&slice);
            let made = core::slice::from_raw_parts(
                crate::bytes::z_slice_data(loan),
                crate::bytes::z_slice_len(loan),
            );
            assert_eq!(made, bytes_of(&table_as(1, OWN_DIGEST, BOUND, &[])));
            crate::bytes::z_slice_drop(crate::bytes::z_slice_move(&mut slice));
        }
    }

    /// The text the door writes of the `len` bytes at `at`, or its code, the string then null.
    fn told_at(at: *const u8, len: usize) -> Result<String, ZResult> {
        let mut text = crate::abi::z_owned_string_t::null_value();
        // SAFETY: a live string that owns nothing, and as many bytes as each caller lends.
        unsafe {
            let code = zext_open_table_to_text(&mut text, at.cast(), len);
            if code != Z_OK {
                assert!(!crate::bytes::z_internal_string_check(&text));
                return Err(code);
            }
            let loan = crate::bytes::z_string_loan(&text);
            let told = core::slice::from_raw_parts(
                crate::bytes::z_string_data(loan).cast::<u8>(),
                crate::bytes::z_string_len(loan),
            );
            let told = core::str::from_utf8(told).expect("a text").to_owned();
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut text));
            Ok(told)
        }
    }

    fn told(table: &[u32]) -> Result<String, ZResult> {
        told_at(table.as_ptr().cast(), core::mem::size_of_val(table))
    }

    /// The text of a table has a line for each thing it states, by the names the layout gives its
    /// fields, and shows a value the device brings by its name. Turned red by a part the text drops, or
    /// by one line for two of them.
    #[test]
    fn the_text_of_a_table_tells_each_thing_it_states() {
        let told = told(&format_1::TABLE).expect("a kept table");
        let head = format!(
            "open table: format {}, {} bytes, ",
            KEPT[0].0,
            4 * format_1::TABLE.len()
        );
        assert!(told.starts_with(&head), "{told}");
        for line in [
            "asks for values of the device's",
            r#"states a policy: id = "send-without-link", value = "refuse""#,
            r#"states a limit: id = "MAX_SUBSCRIPTIONS", unbounded = 0, value = 1"#,
            r#"states a key's value: key = 0x40, value = "client""#,
            r#"states a key's value: key = 0x41, value = "tcp/${device:router}:7447""#,
            "states the node's own address: address = c0000207",
            "states a wait of transport/link/tx: wait = 1, us = 500000",
            "leaves the profile unsaid: none here",
        ] {
            assert_eq!(
                told.lines().filter(|told| *told == line).count(),
                1,
                "{line}\n{told}"
            );
        }
        assert!(told.ends_with('\n'));
    }

    /// Each policy an open decides and each limit is told once: as stated, or as unsaid with the value a
    /// session of this library has of it. Turned red by one left out, or by one told as unsaid that the
    /// table states.
    #[test]
    fn the_text_of_a_table_tells_what_it_leaves_unsaid() {
        use wz_session_core::limits::SESSION_LIMITS;
        use wz_session_core::policy::POLICIES;
        use wz_session_core::policy_binding::Binding;
        let told = told(&format_1::TABLE).expect("a kept table");
        let lines = |start: String| told.lines().filter(|line| line.starts_with(&start)).count();
        let mut unsaid = 0;
        for entry in &POLICIES {
            let id = entry.id();
            let stated = lines(format!("states a policy: id = \"{id}\""));
            assert_eq!(stated, usize::from(id == "send-without-link"), "{id}");
            let left = lines(format!("leaves a policy unsaid: id = \"{id}\""));
            let decided_at_open = entry.binding() != Binding::Build;
            assert_eq!(left, usize::from(decided_at_open && stated == 0), "{id}");
            unsaid += left;
        }
        let limits = crate::session::opening_limits();
        for entry in &SESSION_LIMITS {
            let id = entry.id();
            let line = format!(
                "leaves a limit unsaid: id = \"{id}\", {} here",
                entry.value_in(&limits)
            );
            assert_eq!(lines(line), usize::from(id != "MAX_SUBSCRIPTIONS"), "{id}");
        }
        assert!(unsaid > 0, "a build whose opens decide no policy");
    }

    /// The text holds no secret of a table made by another hand: a password, a private key, as the key's
    /// value or in a locator, wherever the locator stands. Turned red by a text that writes a field as
    /// it stands.
    #[test]
    fn the_text_of_a_table_holds_no_secret() {
        use crate::config::{
            Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
        };
        const LINK: &str = "tcp/192.0.2.1:7447#connect_private_key_base64=c2VjcmV0";
        const PEM: &str = "-----BEGIN PRIVATE KEY-----c2VjcmV0";
        let told = told(&table(&[
            part(
                4,
                &[
                    key(Z_CONFIG_CONNECT_KEY, LINK),
                    key(crate::protections::PASSWORD_KEY, "c2VjcmV0"),
                    key(Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, "c2VjcmV0"),
                    key(Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY, PEM),
                    // No key of a config's: what it holds is not known.
                    joined(&[word(0x144), text("c2VjcmV0")]),
                ],
            ),
            part(12, &[joined(&[text(LINK), text("shared")])]),
            part(
                15,
                &[joined(&[
                    text("cell"),
                    joined(&[joined(&[text(LINK)])]),
                    joined(&[]),
                ])],
            ),
            part(16, &[joined(&[word(1), text(""), text(LINK)])]),
        ]))
        .expect("a table");
        assert!(!told.contains("c2VjcmV0"), "{told}");
        assert_eq!(told.matches("tcp/192.0.2.1:7447#").count(), 4, "{told}");
        assert_eq!(told.matches("value = <8 bytes>").count(), 3, "{told}");
    }

    /// What a later library wrote is told by its number and its length and refuses no text, and no
    /// character of a text ends its line. A statement this library has nothing for is told as one it
    /// refuses. Turned red by a text of the known parts alone: a person would read it as the whole.
    #[test]
    fn the_text_tells_what_this_library_does_not_know() {
        let told = told(&table(&[
            part(2, &[joined(&[text("no-such-policy"), text("on")])]),
            part(4, &[joined(&[word(0x40), text("a\nb"), word(7)])]),
            part(900, &[word(7)]),
            [word(901), joined(&[word(7), word(8)])].concat(),
        ]))
        .expect("a table");
        for line in [
            r#"states a policy: id = "no-such-policy", value = "on", not in this library, which refuses the table"#,
            r#"states a key's value: key = 0x40, value = "a\nb", and 4 bytes unknown to this library, which refuses the table"#,
            "states the part numbered 900, 4 bytes, unknown to this library, which refuses the table",
            "states the part numbered 901, 8 bytes, unknown to this library, which passes it over",
        ] {
            assert!(told.lines().any(|told| told == line), "{line}\n{told}");
        }
    }

    /// The door of the text takes a table at any address and refuses what is none, the string null.
    /// Turned red by a table read where it lies, or by a text of the whole parts before a broken one.
    #[test]
    fn the_door_of_the_text_takes_any_address_and_refuses_what_is_no_table() {
        let whole = bytes_of(&format_1::TABLE);
        let shifted = [&[0u8], whole.as_slice()].concat();
        assert_eq!(
            told_at(shifted[1..].as_ptr(), whole.len()),
            told(&format_1::TABLE)
        );
        assert_eq!(told_at(core::ptr::null(), 0), Err(Z_ERR_NULL));
        assert_eq!(told_at(whole.as_ptr(), usize::MAX), Err(NO_TABLE));
        for short in [0, 4, whole.len() - 4, whole.len() - 1] {
            assert_eq!(told_at(whole.as_ptr(), short), Err(NO_TABLE), "{short}");
        }
        let later = table_as(FORMAT + 1, OWN_DIGEST, 0, &[]);
        assert_eq!(told(&later), Err(ZEXT_ERR_UNSUPPORTED));
        // A row whose text goes past its part, after one that is whole.
        let broken = joined(&[word(0x41), word(40)]);
        let broken = table(&[part(4, &[key(Z_CONFIG_MODE_KEY, "client"), broken])]);
        assert_eq!(told(&broken), Err(NO_TABLE));
        // SAFETY: a null string is refused before anything is read.
        let code = unsafe {
            zext_open_table_to_text(core::ptr::null_mut(), whole.as_ptr().cast(), whole.len())
        };
        assert_eq!(code, Z_ERR_NULL);
    }

    /// Each allocation of the text refused alone is answered as a heap with no room. Turned red by a
    /// text cut short and answered as whole.
    #[test]
    fn a_full_heap_is_answered_in_the_text() {
        let told = crate::test_heap::each_refused(|given| {
            let mut text = crate::abi::z_owned_string_t::null_value();
            let table = &format_1::TABLE;
            // SAFETY: a live string that owns nothing, and the bytes of a table.
            let answer = crate::test_heap::refused_at(given, || unsafe {
                let len = core::mem::size_of_val(table);
                zext_open_table_to_text(&mut text, table.as_ptr().cast(), len)
            });
            // SAFETY: a string the door wrote, or a null one.
            unsafe { crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut text)) };
            answer
        });
        assert!(told > 0, "the text is the heap's: {told}");
    }

    /// Each allocation of the making and of the reading refused alone is answered as a heap with no
    /// room. Turned red by a row written or kept in memory asked for with no answer.
    #[test]
    fn a_full_heap_is_answered_in_the_making_and_in_the_reading() {
        let config = of(r#"{ connect: { endpoints: ["tcp/192.0.2.1:7447"] },
            zext: { policies: { "send-without-link": "refuse" } } }"#);
        let made = crate::test_heap::each_refused(|given| {
            let (made, reached) =
                crate::test_heap::refused_at(given, || table_of(config.state(), 0).map(drop));
            (made.err().unwrap_or(Z_OK), reached)
        });
        assert!(made > 0, "the bytes are the heap's: {made}");
    }
}
