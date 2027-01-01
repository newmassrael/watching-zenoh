// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The message catalog through the `zext_message_catalog_*` doors, driven as a C program drives
//! them: the catalog text handed over once, each message's entry read back, and the e2e sender,
//! receiver and supervision rows made from an entry, each held to the one the program would make
//! by hand through the capability's own doors from the same values.
//!
//! What the reader judges (every refusal, by name) is the model tests' of `wz-app-frame`'s
//! `message_catalog`. What those cannot show is the part a C program relies on: that an entry's
//! numbers and key are where its `has` bits say, that a refusal is a code and a reason that names
//! the rule, and that the handles a catalog makes are the handles the other doors take. The catalog
//! is the reader's synthetic one, deliberately unlike any deployed one.

#![cfg(feature = "message-catalog")]

use std::ffi::{CStr, CString};

use wz_capi_pico::message_catalog::*;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_OK,
};
use wz_capi_pico::{
    z_internal_string_check, z_owned_string_t, z_string_data, z_string_drop, z_string_len,
    z_string_loan, z_string_move,
};

const SYNTHETIC: &str = include_str!("../../../../wz-app-frame/catalog/synthetic.json5");

const NORTH: usize = 0;
const SOUTH: usize = 1;
const POSE: usize = 0;
const MAP: usize = 1;

/// The text of a refusal slot a door wrote, which is then dropped; empty for the null state.
unsafe fn take(out: &mut z_owned_string_t) -> String {
    if !z_internal_string_check(out) {
        return String::new();
    }
    let loaned = z_string_loan(out);
    let len = z_string_len(loaned);
    let text = if len == 0 {
        String::new()
    } else {
        let bytes = std::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), len);
        String::from_utf8_lossy(bytes).into_owned()
    };
    z_string_drop(z_string_move(out));
    text
}

/// A catalog read from `text`, or the code and the reason it was refused with.
fn catalog(text: &str) -> Result<zext_owned_message_catalog_t, (ZResult, String)> {
    let text = CString::new(text).expect("no NUL");
    unsafe {
        let mut this: zext_owned_message_catalog_t = std::mem::zeroed();
        let mut refusal: z_owned_string_t = std::mem::zeroed();
        let rc = zext_message_catalog_new(&mut this, text.as_ptr(), &mut refusal);
        let why = take(&mut refusal);
        if rc == Z_OK {
            assert!(why.is_empty(), "a catalog read leaves no refusal: {why}");
            assert!(zext_internal_message_catalog_check(&this));
            Ok(this)
        } else {
            assert!(
                !zext_internal_message_catalog_check(&this),
                "a refused catalog leaves the null state"
            );
            Err((rc, why))
        }
    }
}

fn release(this: &mut zext_owned_message_catalog_t) {
    unsafe {
        zext_message_catalog_drop(zext_message_catalog_move(this));
        assert!(!zext_internal_message_catalog_check(this));
        zext_message_catalog_drop(zext_message_catalog_move(this));
    }
}

fn entry(this: &zext_owned_message_catalog_t, index: usize) -> (ZResult, zext_message_entry_t) {
    unsafe {
        let mut out = zext_message_entry_t::default();
        let rc = zext_message_catalog_get_entry(zext_message_catalog_loan(this), index, &mut out);
        (rc, out)
    }
}

#[test]
fn each_entry_reads_back_as_the_catalog_states_it() {
    let _program = crate::programs::admit();
    let mut owned = catalog(SYNTHETIC).expect("the synthetic catalog is read");
    let this = unsafe { zext_message_catalog_loan(&owned) };
    unsafe {
        let mut len = 0usize;
        assert_eq!(zext_message_catalog_get_len(this, &mut len), Z_OK);
        assert_eq!(len, 2);
        let mut delay = 0u32;
        assert_eq!(
            zext_message_catalog_get_supervision_start_delay(this, &mut delay),
            Z_OK
        );
        assert_eq!(delay, 750);

        let mut index = usize::MAX;
        let key = CString::new("demo/catalog/map").unwrap();
        assert_eq!(
            zext_message_catalog_find(this, key.as_ptr(), &mut index),
            Z_OK
        );
        assert_eq!(index, MAP);
        assert_eq!(zext_message_catalog_find_id(this, 401, &mut index), Z_OK);
        assert_eq!(index, POSE);
        assert_eq!(
            zext_message_catalog_find_id(this, 999, &mut index),
            ZEXT_ERR_NOT_FOUND
        );
        let name = CString::new("south").unwrap();
        assert_eq!(
            zext_message_catalog_find_node(this, name.as_ptr(), &mut index),
            Z_OK
        );
        assert_eq!(index, SOUTH);
        let nobody = CString::new("east").unwrap();
        assert_eq!(
            zext_message_catalog_find_node(this, nobody.as_ptr(), &mut index),
            ZEXT_ERR_NOT_FOUND
        );

        for (index, node, answer) in [
            (POSE, NORTH, (Z_OK, ZEXT_MESSAGE_PUBLISHES)),
            (POSE, SOUTH, (Z_OK, ZEXT_MESSAGE_SUBSCRIBES)),
            (POSE, 7, (Z_EINVAL, 0)),
            (7, NORTH, (Z_EINVAL, 0)),
        ] {
            let mut direction = 9;
            let code = zext_message_catalog_get_direction(this, index, node, &mut direction);
            assert_eq!((code, direction), answer, "message {index}, node {node}");
        }
    }

    let (rc, pose) = entry(&owned, POSE);
    assert_eq!(rc, Z_OK);
    let key = unsafe { CStr::from_ptr(pose.key_expr) };
    assert_eq!(key.to_str(), Ok("demo/catalog/pose"));
    assert_eq!(pose.id, 401);
    assert_eq!(
        pose.has,
        ZEXT_MESSAGE_HAS_PERIOD | ZEXT_MESSAGE_HAS_PROTECTION | ZEXT_MESSAGE_HAS_SUPERVISION
    );
    assert_eq!(pose.period_ms, 40);
    assert_eq!(
        (pose.supervision_factor, pose.supervision_awaited),
        (4, true)
    );
    assert_eq!((pose.replay_depth, pose.senders), (0, 0));

    let (rc, map) = entry(&owned, MAP);
    assert_eq!(rc, Z_OK);
    assert_eq!(
        map.has,
        ZEXT_MESSAGE_HAS_REPLAY | ZEXT_MESSAGE_HAS_SEGMENT_PROFILE
    );
    assert_eq!(
        (map.period_ms, map.replay_depth),
        (0, 6),
        "an event message"
    );
    assert_eq!(map.supervision_factor, 0);

    let (rc, none) = entry(&owned, 2);
    assert_eq!(rc, Z_EINVAL);
    assert!(none.key_expr.is_null(), "a refused entry is zeroed");
    release(&mut owned);
    let (rc, _) = entry(&owned, POSE);
    assert_eq!(rc, Z_ERR_NULL, "the gravestone");
}

#[test]
fn a_refused_catalog_is_a_code_and_a_reason_that_names_the_rule() {
    let _program = crate::programs::admit();
    let twice = SYNTHETIC.replace("id: 402", "id: 401");
    let (rc, why) = catalog(&twice).unwrap_err();
    assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
    assert!(why.starts_with("duplicate_id at /messages/1/id"), "{why}");

    let deep = SYNTHETIC.replace(
        "replay_depth: 6",
        &format!(
            "replay_depth: {}",
            wz_session_core::caps::CATALOG_REPLAY_DEPTH_MAX + 1
        ),
    );
    let (rc, why) = catalog(&deep).unwrap_err();
    assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
    assert!(
        why.starts_with("replay_depth_out_of_range at /messages/1/replay_depth"),
        "{why}"
    );

    let (rc, why) = catalog("{nodes: [").unwrap_err();
    assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
    assert!(why.starts_with("syntax"), "{why}");

    unsafe {
        let mut this: zext_owned_message_catalog_t = std::mem::zeroed();
        assert_eq!(
            zext_message_catalog_new(&mut this, std::ptr::null(), std::ptr::null_mut()),
            Z_ERR_NULL
        );
        let not_utf8 = [0xFFu8, 0];
        assert_eq!(
            zext_message_catalog_new(&mut this, not_utf8.as_ptr().cast(), std::ptr::null_mut()),
            Z_EINVAL
        );
        assert!(!zext_internal_message_catalog_check(&this));
        let mut len = 9usize;
        assert_eq!(
            zext_message_catalog_get_len(std::ptr::null(), &mut len),
            Z_ERR_NULL
        );
        assert_eq!(len, 0, "a refused read writes zero");
        let mut delay = 9u32;
        assert_eq!(
            zext_message_catalog_get_supervision_start_delay(std::ptr::null(), &mut delay),
            Z_ERR_NULL
        );
        assert_eq!(delay, 0, "a refused read writes zero");
    }
}

#[cfg(all(feature = "e2e-sender", feature = "e2e-receiver"))]
mod e2e {
    use super::*;

    use wz_app_frame::message_catalog::{build_limits, Catalog};
    use wz_capi_pico::e2e_receiver::*;
    use wz_capi_pico::e2e_sender::*;
    use wz_capi_pico::e2e_verdict::*;

    /// The profile and values texts a program would hand the e2e doors by hand for the pose
    /// message, as the node at `address`.
    fn by_hand(address: u64) -> (CString, CString) {
        let read = Catalog::parse(SYNTHETIC, build_limits()).expect("read");
        let profile = CString::new(read.e2e_profiles()[0].text()).unwrap();
        let values = CString::new(format!(
            r#"{{"ident": {{"group": 21, "msg": 300}}, "cell": {{"kind": 6}}, "@address": {address}}}"#
        ))
        .unwrap();
        (profile, values)
    }

    const NORTH_ADDRESS: u64 = 0x0007_A100;
    const SOUTH_ADDRESS: u64 = 0x0007_B200;

    unsafe fn protect(tx: &zext_owned_e2e_sender_t, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; 64];
        let mut written = 0usize;
        let rc = zext_e2e_sender_protect(
            zext_e2e_sender_loan(tx),
            0,
            payload.as_ptr(),
            payload.len(),
            out.as_mut_ptr(),
            out.len(),
            &mut written,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        assert_eq!(rc, Z_OK);
        out.truncate(written);
        out
    }

    unsafe fn judge(rx: &zext_owned_e2e_receiver_t, frame: &[u8], now: u64) -> zext_e2e_verdict_t {
        let mut verdict = zext_e2e_verdict_t::default();
        let rc = zext_e2e_receiver_judge(
            zext_e2e_receiver_loan(rx),
            0,
            frame.as_ptr(),
            frame.len(),
            now,
            &mut verdict,
        );
        assert_eq!(rc, Z_OK);
        verdict
    }

    #[test]
    fn the_sender_and_receiver_a_catalog_makes_are_those_made_by_hand() {
        let _program = crate::programs::admit();
        let mut owned = catalog(SYNTHETIC).expect("read");
        let this = unsafe { zext_message_catalog_loan(&owned) };
        unsafe {
            let mut from_catalog: zext_owned_e2e_sender_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_sender_from_catalog(
                    &mut from_catalog,
                    this,
                    POSE,
                    NORTH,
                    std::ptr::null(),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let (profile, values) = by_hand(NORTH_ADDRESS);
            let mut hand: zext_owned_e2e_sender_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_sender_new(
                    &mut hand,
                    profile.as_ptr(),
                    values.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let mut frames = Vec::new();
            let payloads: [&[u8]; 3] = [&[0x11, 0x22], &[], &[0x11, 0x22]];
            for payload in payloads {
                let a = protect(&from_catalog, payload);
                assert_eq!(a, protect(&hand, payload));
                frames.push(a);
            }

            let mut rx_catalog: zext_owned_e2e_receiver_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_receiver_from_catalog(
                    &mut rx_catalog,
                    this,
                    POSE,
                    SOUTH,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let (profile, expected) = by_hand(SOUTH_ADDRESS);
            let mut rx_hand: zext_owned_e2e_receiver_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_receiver_new(
                    &mut rx_hand,
                    profile.as_ptr(),
                    expected.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let mut statuses = Vec::new();
            for (n, frame) in frames.iter().enumerate() {
                let now = 40 * n as u64;
                let a = judge(&rx_catalog, frame, now);
                assert_eq!(a, judge(&rx_hand, frame, now));
                statuses.push(a.status);
            }
            assert_eq!(statuses, [ZEXT_E2E_FIRST, ZEXT_E2E_OK, ZEXT_E2E_OK]);

            for tx in [&mut from_catalog, &mut hand] {
                zext_e2e_sender_drop(zext_e2e_sender_move(tx));
            }
            for rx in [&mut rx_catalog, &mut rx_hand] {
                zext_e2e_receiver_drop(zext_e2e_receiver_move(rx));
            }
        }
        release(&mut owned);
    }

    #[test]
    fn a_piece_the_entry_does_not_give_is_refused_by_code_and_reason() {
        let _program = crate::programs::admit();
        let mut owned = catalog(SYNTHETIC).expect("read");
        let this = unsafe { zext_message_catalog_loan(&owned) };
        unsafe {
            let mut tx: zext_owned_e2e_sender_t = std::mem::zeroed();
            let mut refusal: z_owned_string_t = std::mem::zeroed();
            let mut sender = |index: usize, node: usize, refusal: &mut z_owned_string_t| {
                zext_e2e_sender_from_catalog(&mut tx, this, index, node, std::ptr::null(), refusal)
            };
            assert_eq!(
                sender(POSE, SOUTH, &mut refusal),
                Z_ERR_CONFIG_INVALID_VALUE
            );
            assert!(take(&mut refusal).contains("does not publish"));
            assert_eq!(sender(MAP, SOUTH, &mut refusal), Z_ERR_CONFIG_INVALID_VALUE);
            assert!(take(&mut refusal).contains("not protected"));
            assert_eq!(sender(9, NORTH, &mut refusal), Z_EINVAL);
            assert_eq!(sender(POSE, 9, &mut refusal), Z_EINVAL);
            assert!(
                !zext_internal_e2e_sender_check(&tx),
                "a refusal leaves the null state"
            );

            let mut options: zext_e2e_sender_options_t = std::mem::zeroed();
            options.struct_size = core::mem::size_of::<zext_e2e_sender_options_t>();
            zext_e2e_sender_options_default(&mut options);
            options.rollover = 9;
            assert_eq!(
                zext_e2e_sender_from_catalog(
                    &mut tx,
                    this,
                    POSE,
                    NORTH,
                    &options,
                    std::ptr::null_mut()
                ),
                Z_EINVAL
            );

            let mut rx: zext_owned_e2e_receiver_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_receiver_from_catalog(&mut rx, this, POSE, NORTH, &mut refusal),
                Z_ERR_CONFIG_INVALID_VALUE
            );
            assert!(take(&mut refusal).contains("does not subscribe"));
            assert_eq!(
                zext_e2e_receiver_from_catalog(
                    &mut rx,
                    std::ptr::null(),
                    POSE,
                    SOUTH,
                    std::ptr::null_mut()
                ),
                Z_ERR_NULL
            );
            assert!(!zext_internal_e2e_receiver_check(&rx));
        }
        release(&mut owned);
    }

    /// A message whose two publishers' sender identities the profile derives from their
    /// addresses, bound to a receiver's slots.
    const SENDERS: &str = r#"{
      nodes: [{name: 'east', address: '0x300'}, {name: 'west', address: '0x600'}, {name: 'hub'}],
      e2e_profiles: {
        q: {name: 'q',
            fields: [{name: 'crc', bytes: 1}, {name: 'counter', bytes: 1},
                     {name: 'length', bytes: 1},
                     {name: 'cell', bytes: 2,
                      split: [{name: 'kind', lsb: 12, width: 4},
                              {name: 'sender', lsb: 0, width: 12,
                               derive: {from: 'address', mask: '0xF00', xor: '0x9'}}]}],
            crc: {field: 'crc', width: 8, poly: '0x2F', init: '0xFF', refin: false,
                  refout: false, xorout: '0x00', cover: ['counter', 'length', 'cell', '@payload']},
            length: {field: 'length', counts: 'frame'},
            counter: {field: 'counter', max_gap: 2, timeout_ms: 100},
            cell: {field: 'cell', kind: 'kind', sender: 'sender'}},
      },
      messages: [{key_expr: 'demo/two', id: 7, publishers: ['east', 'west'], subscribers: ['hub'],
                  period_ms: 25, protection: {profile: 'q', values: {cell: {kind: 3}}},
                  senders: [{node: 'east', id: '0x309'}, {node: 'west', id: '0x609'}],
                  supervision: {factor: 2}}],
    }"#;

    #[cfg(feature = "e2e-sender-demux")]
    #[test]
    fn a_receiver_of_listed_senders_judges_each_in_its_bound_slot() {
        let _program = crate::programs::admit();
        let mut owned = catalog(SENDERS).expect("read");
        let this = unsafe { zext_message_catalog_loan(&owned) };
        unsafe {
            let mut rx: zext_owned_e2e_receiver_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_receiver_from_catalog(&mut rx, this, 0, 2, std::ptr::null_mut()),
                Z_OK
            );
            let mut west: zext_owned_e2e_sender_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_sender_from_catalog(
                    &mut west,
                    this,
                    0,
                    1,
                    std::ptr::null(),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let verdict = judge(&rx, &protect(&west, b"w"), 0);
            assert_eq!(verdict.status, ZEXT_E2E_FIRST);
            assert_ne!(verdict.has & ZEXT_E2E_HAS_STREAM, 0);
            assert_eq!(
                (verdict.stream, verdict.sender),
                (1, 0x609),
                "west's bound slot"
            );
            let mut slot_sender = 0u64;
            assert_eq!(
                zext_e2e_receiver_get_slot_sender_id(
                    zext_e2e_receiver_loan(&rx),
                    0,
                    &mut slot_sender
                ),
                Z_OK
            );
            assert_eq!(
                slot_sender, 0x309,
                "east's slot is bound before its first frame"
            );
            zext_e2e_sender_drop(zext_e2e_sender_move(&mut west));
            zext_e2e_receiver_drop(zext_e2e_receiver_move(&mut rx));
        }
        release(&mut owned);
    }

    #[cfg(not(feature = "e2e-sender-demux"))]
    #[test]
    fn a_build_without_sender_slots_refuses_a_receiver_of_listed_senders_by_name() {
        let _program = crate::programs::admit();
        let mut owned = catalog(SENDERS).expect("read");
        let this = unsafe { zext_message_catalog_loan(&owned) };
        unsafe {
            let mut rx: zext_owned_e2e_receiver_t = std::mem::zeroed();
            assert_eq!(
                zext_e2e_receiver_from_catalog(&mut rx, this, 0, 2, std::ptr::null_mut()),
                wz_capi_pico::result::ZEXT_ERR_UNSUPPORTED
            );
            assert!(!zext_internal_e2e_receiver_check(&rx));
        }
        release(&mut owned);
    }
}

#[cfg(all(feature = "e2e-supervision", feature = "time-base"))]
mod supervision {
    use super::*;

    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    use wz_capi_pico::closures::{
        zext_closure_stream_loss, zext_closure_stream_loss_move, zext_owned_closure_stream_loss_t,
        zext_stream_loss_t as LossEvent,
    };
    use wz_capi_pico::result::Z_ERR_OVERFLOW;
    use wz_capi_pico::stream_supervision::*;
    use wz_capi_pico::time_base::{
        zext_loaned_time_base_t, zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan,
        zext_time_base_move, zext_time_base_new_in, zext_time_base_storage_size, zext_time_base_t,
    };
    use wz_host_test_support::program_storage::ProgramStorage;

    /// The program's model time in milliseconds, which its time base hands over as nanoseconds.
    struct ModelClock(AtomicU32);

    unsafe extern "C" fn read_ns(context: *mut c_void) -> u64 {
        u64::from((*(context as *const ModelClock)).0.load(Ordering::SeqCst)) * 1_000_000
    }

    /// The program's time base over `clock`.
    fn time_base(clock: &ModelClock) -> zext_owned_time_base_t {
        let calls = zext_time_base_t {
            struct_size: std::mem::size_of::<zext_time_base_t>(),
            context: clock as *const ModelClock as *mut c_void,
            now_ns: Some(read_ns),
            drop: None,
        };
        unsafe {
            let storage = ProgramStorage::leaked(zext_time_base_storage_size);
            let mut made: zext_owned_time_base_t = std::mem::zeroed();
            assert_eq!(
                zext_time_base_new_in(&mut made, storage.at(), storage.bytes(), &calls),
                Z_OK
            );
            made
        }
    }

    #[derive(Default)]
    struct Losses(Mutex<Vec<(u32, u32, u8)>>);

    unsafe extern "C" fn on_loss(loss: *const LossEvent, context: *mut c_void) {
        let losses = &*(context as *const Losses);
        let loss = &*loss.cast::<zext_stream_loss_t>();
        losses
            .0
            .lock()
            .unwrap()
            .push((loss.stream, loss.sender, loss.errors));
    }

    struct Supervisor {
        owned: zext_owned_stream_supervisor_t,
        _storage: ProgramStorage,
    }

    fn supervisor(
        start_delay_ms: u32,
        time_base: *const zext_loaned_time_base_t,
        losses: &Losses,
    ) -> Supervisor {
        unsafe {
            let mut len = 0;
            assert_eq!(zext_stream_supervisor_storage_size(4, 16, &mut len), Z_OK);
            let storage = ProgramStorage::holding(len, 1);
            let mut owned: zext_owned_stream_supervisor_t = std::mem::zeroed();
            assert_eq!(
                zext_stream_supervisor_new_in(
                    &mut owned,
                    storage.at(),
                    storage.bytes(),
                    4,
                    16,
                    start_delay_ms,
                    time_base,
                ),
                Z_OK
            );
            let mut closure = zext_owned_closure_stream_loss_t {
                context: std::ptr::null_mut(),
                call: None,
                drop: None,
            };
            assert_eq!(
                zext_closure_stream_loss(
                    &mut closure,
                    Some(on_loss),
                    None,
                    losses as *const Losses as *mut c_void,
                ),
                Z_OK
            );
            assert_eq!(
                zext_stream_supervisor_set_callback(
                    zext_stream_supervisor_loan_mut(&mut owned),
                    zext_closure_stream_loss_move(&mut closure),
                ),
                Z_OK
            );
            Supervisor {
                owned,
                _storage: storage,
            }
        }
    }

    #[test]
    fn the_rows_a_catalog_adds_supervise_as_the_rows_added_by_hand() {
        let _program = crate::programs::admit();
        let mut owned = catalog(SYNTHETIC).expect("read");
        let this = unsafe { zext_message_catalog_loan(&owned) };
        let mut delay = 0;
        assert_eq!(
            unsafe { zext_message_catalog_get_supervision_start_delay(this, &mut delay) },
            Z_OK
        );
        let clock = ModelClock(AtomicU32::new(1_000));
        let (by_catalog, by_hand) = (Losses::default(), Losses::default());
        let mut program_time = time_base(&clock);
        let reading = unsafe { zext_time_base_loan(&program_time) };
        let mut a = supervisor(delay, reading, &by_catalog);
        let mut b = supervisor(delay, reading, &by_hand);
        unsafe {
            zext_time_base_drop(zext_time_base_move(&mut program_time));
            let (sa, sb) = (
                zext_stream_supervisor_loan_mut(&mut a.owned),
                zext_stream_supervisor_loan_mut(&mut b.owned),
            );
            let mut rows = 0usize;
            assert_eq!(
                zext_message_catalog_get_supervision_rows(
                    this,
                    POSE,
                    SOUTH,
                    &mut rows,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert_eq!(rows, 1);
            let mut streams = [u32::MAX; 1];
            let mut written = usize::MAX;
            assert_eq!(
                zext_message_catalog_supervise(
                    this,
                    POSE,
                    SOUTH,
                    sa,
                    streams.as_mut_ptr(),
                    streams.len(),
                    &mut written,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert_eq!(written, 1);
            let mut by_hand_stream = u32::MAX;
            assert_eq!(
                zext_stream_supervisor_add(sb, 40, 4, NORTH as u32, true, &mut by_hand_stream),
                Z_OK
            );
            assert_eq!(streams[0], by_hand_stream);

            // The first poll starts the delay, the delay's end activates, and a deadline
            // of 40 x 4 ms after it the stream that never arrived is lost, on both.
            for (now, told) in [(1_000, 0), (1_750, 0), (1_910, 0), (1_911, 1)] {
                clock.0.store(now, Ordering::SeqCst);
                for s in [sa, sb] {
                    let mut n = usize::MAX;
                    assert_eq!(zext_stream_supervisor_poll(s, &mut n), Z_OK);
                    assert_eq!(n, told, "at {now}");
                }
            }
            let seen = by_catalog.0.lock().unwrap().clone();
            assert_eq!(seen, *by_hand.0.lock().unwrap());
            assert_eq!(seen, [(streams[0], NORTH as u32, 1)]);

            assert_eq!(
                zext_message_catalog_supervise(
                    this,
                    POSE,
                    SOUTH,
                    sa,
                    streams.as_mut_ptr(),
                    0,
                    &mut written,
                    std::ptr::null_mut()
                ),
                Z_ERR_OVERFLOW,
                "no room for the row"
            );
            assert_eq!(written, 0);
            let mut refusal: z_owned_string_t = std::mem::zeroed();
            assert_eq!(
                zext_message_catalog_supervise(
                    this,
                    MAP,
                    NORTH,
                    sa,
                    streams.as_mut_ptr(),
                    streams.len(),
                    &mut written,
                    &mut refusal
                ),
                Z_ERR_CONFIG_INVALID_VALUE
            );
            assert!(take(&mut refusal).contains("not supervised"));

            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut a.owned));
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut b.owned));
        }
        release(&mut owned);
    }
}

/// A refused catalog's reason is the reader's refusal whole, and a key a C string cannot carry is
/// refused at its place. Turned red by a word of either changed.
#[test]
fn a_refused_catalog_says_why_in_these_words() {
    let _program = crate::programs::admit();
    let said: Vec<String> = [
        "{nodes: [",
        r"{nodes: [{name: 'a'}], messages: [{key_expr: 'k\u0000x', id: 1, publishers: ['a'], subscribers: []}]}",
    ]
    .iter()
    .map(|text| {
        let (rc, why): (ZResult, String) = catalog(text).expect_err("refused");
        format!("{rc}: {why}")
    })
    .collect();
    assert_eq!(said, REFUSED_WORDS);
}

/// What `a_refused_catalog_says_why_in_these_words` holds each text to: the code and the reason.
const REFUSED_WORDS: &[&str] = &[
    "-89: syntax: not JSON5 at byte 9: expected ] closing an array",
    "-89: key_expr at /messages/0/key_expr: a NUL byte, which a C string cannot carry",
];
