// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors whose answers are the replies a session's one peer sends: a get told how it ended
//! (`zext_get`, `zext_liveliness_get`, with `zext_get_options_t`), a get addressed to one node
//! (`zext_get` with a destination), the node each reply came from (`zext_reply_get_link_peer`), and a replay
//! subscriber that asks each publisher that appears for what it last sent and hands on the replies
//! and the live samples it judged (`zext_replay_subscriber_*`). The session is
//! `wz_fuzz_pico_ext::far_end`'s, with its `targeted-query` policy stated on, and every byte the
//! peer sends (the replies, the finals, the declarations of the publishers' queryables, the live
//! samples) is the fuzzer's.
//!
//! Input: the operations, each a unit behind its two-byte little-endian length whose first byte
//! chooses it and whose rest are its arguments:
//!
//! | op % 10 | operation |
//! |---------|-----------|
//! | 0       | the rest, as the network messages of a Frame the far end sends (reliable when `op / 10` is even) |
//! | 1       | the rest, as a transport message the far end sends |
//! | 2       | the program's time moves on by `arg` milliseconds (two bytes) |
//! | 3       | a get with the wz options the next bytes state (whether its end is told, its destination, its fallback, a struct cut short), on a key `arg` picks, its parameters the rest |
//! | 4       | a liveliness get with the wz options the next bytes state |
//! | 5       | a get addressed to the far end, to a node the next 16 bytes name, or to no node |
//! | 6       | a replay subscriber made, with a table, a store, a depth and deadlines the next bytes state |
//! | 7       | the replay subscriber polled, its phase and its counts read |
//! | 8       | the replay subscriber dropped, and dropped again |
//! | 9       | a step |
//!
//! Held beside not crashing and the harness's own promises: a get's closure is called with no
//! reply after its drop or after its end was told; its end is told once, before its drop, and only
//! when the program asked for it with options the door could read; a get the door refused is told
//! `ZEXT_GET_REFUSED` and one it took is told any end but that; every get's drop has run once
//! the session is closed; an ok reply names the far end as its link's node, and the error a get ends
//! with without it names none (`contract::reply_link_peer`). A replay subscriber's
//! refusal runs its `drop(context)` before the door returns, and so does its drop, once; it hands on
//! nothing after; each sample it hands on states its own size, flags that are 0 or 1, no node for a
//! live sample and the far end for a reply; its phase is one the header names, and
//! `ZEXT_REPLAY_NO_SUBSCRIBER` once dropped.

#![no_main]

use std::cell::Cell;
use std::ffi::{c_void, CStr};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::closures::{
    zext_closure_replay_sample, zext_closure_replay_sample_move,
    zext_owned_closure_replay_sample_t, zext_replay_sample_t as Lent,
};
use wz_capi_pico::e2e_receiver::*;
use wz_capi_pico::get_end::*;
use wz_capi_pico::liveliness::{z_liveliness_get_options_default, z_liveliness_get_options_t};
use wz_capi_pico::replay_subscriber::*;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL,
    Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use wz_capi_pico::zid::z_id_t;
use wz_capi_pico::{
    z_closure_reply, z_closure_reply_move, z_get_options_default, z_get_options_t,
    z_loaned_reply_t, z_owned_closure_reply_t, z_reply_is_ok, z_reply_ok, z_sample_payload,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
};
use wz_fuzz_pico_ext::contract::reply_link_peer;
use wz_fuzz_pico_ext::far_end::{far_zid, FarEnd};
use wz_fuzz_pico_ext::{empty_string, stated, take_string, Reader};
use wz_host_test_support::fed_input::units;
use wz_host_test_support::program_storage::ProgramStorage;
use wz_session_wire_fixtures::FIXTURE_LISTENER_ZID;

/// The keys a get is asked on.
const KEYS: [&CStr; 3] = [c"demo/fuzz/**", c"demo/fuzz/one", c"**"];
/// The replay subscriber's key, and the suffix its publishers' queryables are declared on.
const REPLAY_KEY: &CStr = c"demo/fuzz/replay";
const REPLAY_SUFFIX: &CStr = c"/ask";

/// A 32-bit CRC first on the wire, a two-byte counter and a length: synthetic.
const PROFILE: &CStr = cr#"{
  "name": "fuzz-replay",
  "fields": [
    {"name": "crc", "bytes": 4},
    {"name": "counter", "bytes": 2},
    {"name": "length", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
          "cover": ["counter", "length", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 60000}
}"#;

/// The most gets one input asks.
const GETS: usize = 32;

/// What became of one get, kept until the input ends so a late call lands in it.
#[derive(Default)]
struct Asked {
    replies: Cell<usize>,
    ends: Cell<usize>,
    end: Cell<u8>,
    drops: Cell<usize>,
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let asked = &*(context as *const Asked);
    assert_eq!(
        asked.drops.get(),
        0,
        "a get's closure was called after its drop"
    );
    assert_eq!(
        asked.ends.get(),
        0,
        "a get's closure was called after its end was told"
    );
    assert!(!reply.is_null(), "a get was handed a null reply");
    if z_reply_is_ok(reply) {
        let sample = z_reply_ok(reply);
        assert!(!sample.is_null(), "an ok reply has no sample");
        assert!(
            !z_sample_payload(sample).is_null(),
            "an ok reply's sample has no payload"
        );
    }
    reply_link_peer(reply);
    asked.replies.set(asked.replies.get() + 1);
}

unsafe extern "C" fn on_end(end: zext_get_end_t, context: *mut c_void) {
    let asked = &*(context as *const Asked);
    assert_eq!(asked.drops.get(), 0, "a get's end was told after its drop");
    assert!(end <= ZEXT_GET_REFUSED, "a get's end of {end}");
    asked.ends.set(asked.ends.get() + 1);
    asked.end.set(end);
}

unsafe extern "C" fn on_get_drop(context: *mut c_void) {
    let asked = &*(context as *const Asked);
    asked.drops.set(asked.drops.get() + 1);
}

/// A reply closure over `asked`.
fn closure(asked: &Asked) -> z_owned_closure_reply_t {
    let mut closure: z_owned_closure_reply_t = unsafe { core::mem::zeroed() };
    // SAFETY: `closure` is writable; `asked` outlives the get, kept until the input ends.
    let rc = unsafe {
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_get_drop),
            asked as *const Asked as *mut c_void,
        )
    };
    assert_eq!(rc, Z_OK, "z_closure_reply");
    closure
}

/// Hold what a door that tells a get's end answered: `told` whether the program asked for the end
/// with options the door could read.
fn ended(door: &str, asked: &Asked, rc: ZResult, told: bool) {
    if !told {
        assert_eq!(
            asked.ends.get(),
            0,
            "{door}: told an end the program did not ask for"
        );
        return;
    }
    if rc != Z_OK {
        assert_eq!(
            asked.ends.get(),
            1,
            "{door}: refused with {rc} and its end told {} times",
            asked.ends.get()
        );
        assert_eq!(
            asked.end.get(),
            ZEXT_GET_REFUSED,
            "{door}: refused with {rc} and told end {}",
            asked.end.get()
        );
        assert_eq!(
            asked.drops.get(),
            1,
            "{door}: refused with {rc} and its drop did not run"
        );
    } else if asked.ends.get() > 0 {
        assert_ne!(
            asked.end.get(),
            ZEXT_GET_REFUSED,
            "{door}: took the get and told it refused"
        );
    }
}

/// The wz options of a get, as the fuzzer's bytes state them, and whether its end is told.
struct GetOptions {
    ended: Option<zext_get_end_fn>,
    /// The node the get is addressed to; boxed, so the options' pointer to it stays put.
    destination: Option<Box<z_id_t>>,
    fallback: u8,
    /// The end is asked for in a struct the door reads.
    told: bool,
    /// The struct is cut short of its first version, which the size rule refuses.
    cut: bool,
}

impl GetOptions {
    fn read(a: &mut Reader) -> Self {
        let how = a.u8();
        let ended = (how & 1 != 0).then_some(on_end as zext_get_end_fn);
        let destination = match (how >> 1) & 3 {
            0 => None,
            1 => Some(Box::new(far_zid())),
            2 => {
                let mut named = Box::new(far_zid());
                for byte in named.id.iter_mut() {
                    *byte = a.u8();
                }
                Some(named)
            }
            _ => Some(Box::new(z_id_t { id: [0; 16] })),
        };
        let fallback = if how & 8 != 0 { a.u8() } else { 0 };
        let cut = how & 16 != 0;
        Self {
            told: ended.is_some() && !cut,
            ended,
            destination,
            fallback,
            cut,
        }
    }

    fn destination(&self) -> *const z_id_t {
        self.destination
            .as_deref()
            .map_or(core::ptr::null(), |id| id as *const z_id_t)
    }

    /// The options of `zext_get`, made by its default door.
    fn get(&self) -> zext_get_options_t {
        let mut options: zext_get_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_get_options_t>();
        // SAFETY: `options` is writable for its size.
        unsafe { zext_get_options_default(&mut options) };
        options.ended = self.ended;
        options.destination = self.destination();
        options.fallback = self.fallback;
        if self.cut {
            // A byte short of the whole is a program built before `link_report`, which is taken: the
            // first version ends where `link_report` begins (zext/routing.h, get-link-report).
            options.struct_size = core::mem::offset_of!(zext_get_options_t, link_report) - 1;
        }
        options
    }

    /// The options of `zext_liveliness_get`, made by its default door.
    fn liveliness(&self) -> zext_liveliness_get_options_t {
        let mut options: zext_liveliness_get_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_liveliness_get_options_t>();
        // SAFETY: `options` is writable for its size.
        unsafe { zext_liveliness_get_options_default(&mut options) };
        options.ended = self.ended;
        options.destination = self.destination();
        options.fallback = self.fallback;
        if self.cut {
            options.struct_size -= 1;
        }
        options
    }
}

/// A get's upstream options with a timeout of `arg` and the target and consolidation the next
/// bytes pick.
fn get_options(a: &mut Reader) -> z_get_options_t {
    let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
    // SAFETY: `options` is writable.
    unsafe { z_get_options_default(&mut options) };
    options.timeout_ms = u64::from(a.u16());
    options.target = (a.u8() % 3).into();
    options
}

/// A view of `key`.
fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = unsafe { core::mem::zeroed() };
    // SAFETY: `key` is NUL-terminated and outlives the view's use.
    assert_eq!(
        unsafe { z_view_keyexpr_from_str(&mut view, key.as_ptr()) },
        Z_OK
    );
    view
}

fn get(far: &FarEnd, asked: &Asked, a: &mut Reader) {
    let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
    let mut options = get_options(a);
    let ext = GetOptions::read(a);
    let wz = ext.get();
    let parameters = a.c_field();
    let mut closure = closure(asked);
    // SAFETY: a live session; every pointer is live for the call; the closure is moved in.
    let rc = unsafe {
        zext_get(
            far.session(),
            z_view_keyexpr_loan(&key),
            parameters.as_ptr(),
            z_closure_reply_move(&mut closure),
            &mut options,
            &wz,
        )
    };
    if ext.cut {
        assert_eq!(rc, Z_EINVAL, "zext_get with options short of their base");
    }
    if !ext.cut && ext.fallback != 0 {
        assert_ne!(rc, Z_OK, "zext_get took a fallback it does not have");
    }
    ended("zext_get", asked, rc, ext.told);
    drop(ext.destination);
}

fn liveliness_get(far: &FarEnd, asked: &Asked, a: &mut Reader) {
    let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
    let mut options: z_liveliness_get_options_t = unsafe { core::mem::zeroed() };
    // SAFETY: `options` is writable.
    assert_eq!(
        unsafe { z_liveliness_get_options_default(&mut options) },
        Z_OK
    );
    options.timeout_ms = u64::from(a.u16());
    let ext = GetOptions::read(a);
    let wz = ext.liveliness();
    let mut closure = closure(asked);
    // SAFETY: a live session; every pointer is live for the call; the closure is moved in.
    let rc = unsafe {
        zext_liveliness_get(
            far.session(),
            z_view_keyexpr_loan(&key),
            z_closure_reply_move(&mut closure),
            &mut options,
            &wz,
        )
    };
    if ext.cut {
        assert_eq!(
            rc, Z_EINVAL,
            "zext_liveliness_get with options short of their struct"
        );
    } else if ext.fallback != 0 {
        assert_ne!(rc, Z_OK, "zext_liveliness_get took a fallback");
    } else if ext.destination.as_ref().is_some_and(|to| to.id == [0; 16]) {
        assert_ne!(rc, Z_OK, "zext_liveliness_get took an id of no bytes");
    }
    ended("zext_liveliness_get", asked, rc, ext.told);
    drop(ext.destination);
}

fn get_to_peer(far: &FarEnd, asked: &Asked, a: &mut Reader) {
    let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
    let mut options = get_options(a);
    let mut peer = far_zid();
    match a.u8() % 3 {
        0 => {}
        1 => {
            for byte in peer.id.iter_mut() {
                *byte = a.u8();
            }
        }
        _ => peer.id = [0; 16],
    }
    let wz = zext_get_options_t {
        destination: &peer,
        ..Default::default()
    };
    let mut closure = closure(asked);
    // SAFETY: a live session; every pointer is live for the call; the closure is moved in.
    let rc = unsafe {
        zext_get(
            far.session(),
            z_view_keyexpr_loan(&key),
            core::ptr::null(),
            z_closure_reply_move(&mut closure),
            &mut options,
            &wz,
        )
    };
    if peer.id == [0; 16] {
        assert_ne!(rc, Z_OK, "zext_get to no node");
    }
    if rc != Z_OK {
        assert_eq!(
            asked.drops.get(),
            1,
            "zext_get to a node refused with {rc} and its drop did not run"
        );
    }
}

/// A replay subscriber the input made, with the storage it was lent and what it handed on.
struct Replay {
    owned: zext_owned_replay_subscriber_t,
    seen: Box<ReplaySeen>,
    _storage: ProgramStorage,
}

/// What a replay subscriber handed the program.
#[derive(Default)]
struct ReplaySeen {
    samples: Cell<usize>,
    drops: Cell<usize>,
}

unsafe extern "C" fn on_replayed(sample: *const Lent, context: *mut c_void) {
    let seen = &*(context as *const ReplaySeen);
    assert_eq!(
        seen.drops.get(),
        0,
        "a replay subscriber handed a sample on after its drop"
    );
    assert!(
        !sample.is_null(),
        "a replay subscriber handed on a null sample"
    );
    let sample = &*sample.cast::<zext_replay_sample_t>();
    assert_eq!(
        sample.struct_size,
        core::mem::size_of::<zext_replay_sample_t>(),
        "a replayed sample states a size other than its struct's"
    );
    // The flags are read as the bytes the library wrote, so a byte past a bool's two is found
    // before it is read as one.
    let from_replay = core::ptr::addr_of!(sample.from_replay).cast::<u8>().read();
    assert!(
        from_replay <= 1,
        "a replayed sample's from_replay of {from_replay}"
    );
    let judged = core::ptr::addr_of!(sample.judged).cast::<u8>().read();
    assert!(judged <= 1, "a replayed sample's judged of {judged}");
    assert!(
        sample.len == 0 || !sample.frame.is_null(),
        "a replayed sample of {} bytes at null",
        sample.len
    );
    let verdict = sample
        .verdict
        .as_ref()
        .expect("a replayed sample with no verdict");
    assert_eq!(
        verdict.struct_size,
        core::mem::size_of_val(verdict),
        "a replayed sample's verdict states a size other than its struct's"
    );
    let len = usize::from(sample.zid_len);
    assert!(
        len <= sample.zid.len(),
        "a replayed sample's node of {len} bytes"
    );
    if sample.from_replay {
        assert_eq!(
            &sample.zid[..len],
            &FIXTURE_LISTENER_ZID[..],
            "a reply names a node other than the far end"
        );
    } else {
        assert_eq!(len, 0, "a live sample names a node");
    }
    assert!(
        sample.zid[len..].iter().all(|&b| b == 0),
        "a replayed sample's node is not zero past its length"
    );
    seen.samples.set(seen.samples.get() + 1);
}

unsafe extern "C" fn on_replay_drop(context: *mut c_void) {
    let seen = &*(context as *const ReplaySeen);
    seen.drops.set(seen.drops.get() + 1);
}

/// A receiver of [`PROFILE`]'s frames, in one stream.
fn receiver() -> zext_owned_e2e_receiver_t {
    let mut options: zext_e2e_receiver_options_t = unsafe { core::mem::zeroed() };
    options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
    // SAFETY: `options` is writable.
    unsafe { zext_e2e_receiver_options_default(&mut options) };
    options.streams = 1;
    let mut this: zext_owned_e2e_receiver_t = unsafe { core::mem::zeroed() };
    let mut refusal = empty_string();
    // SAFETY: every argument is valid for the call.
    let rc = unsafe {
        zext_e2e_receiver_new(
            &mut this,
            PROFILE.as_ptr(),
            core::ptr::null(),
            &options,
            &mut refusal,
        )
    };
    let why = unsafe { take_string("e2e_receiver_new", &mut refusal) };
    assert_eq!(
        rc, Z_OK,
        "e2e_receiver_new of the target's own profile: {why}"
    );
    this
}

fn replay_new(far: &FarEnd, a: &mut Reader) -> Option<Replay> {
    let slot_count = usize::from(a.u8() % 5);
    let depth = usize::from(a.u8() % 9);
    let held_cell = usize::from(a.u8());
    let cells = usize::from(a.u8() % 5);
    let progress_ms = u32::from(a.u16());
    let round_ms = u32::from(a.u16());
    let max_in_flight = usize::from(a.u8() % 4);
    let seen = Box::new(ReplaySeen::default());
    let mut options: zext_replay_subscriber_options_t = unsafe { core::mem::zeroed() };
    options.struct_size = core::mem::size_of::<zext_replay_subscriber_options_t>();
    // SAFETY: `options` is writable for its size.
    unsafe { zext_replay_subscriber_options_default(&mut options) };
    options.slot_count = slot_count;
    options.held_count = cells;
    options.held_cell = held_cell;
    options.depth = depth;
    options.max_in_flight = max_in_flight;
    options.progress_ms = progress_ms;
    options.round_ms = round_ms;
    // The replay's deadlines are read on the time the far end's session is timed by.
    options.time_base = far.time_base().cast();
    let mut size = 0;
    // SAFETY: both are this frame's.
    let sized = unsafe { zext_replay_subscriber_storage_size(&options, &mut size) };
    stated("replay_subscriber_storage_size", sized, &[Z_OK, Z_EINVAL]);
    // At most a byte fewer than was asked, which is refused.
    let short = usize::from(a.u8() % 8 == 0);
    let storage = ProgramStorage::holding(size.saturating_sub(short), usize::from(a.u8() % 16));
    let (at, len) = (storage.at(), storage.bytes());
    let key = view(REPLAY_KEY);
    let mut rx = receiver();
    let mut callback = zext_owned_closure_replay_sample_t {
        context: core::ptr::null_mut(),
        call: None,
        drop: None,
    };
    // SAFETY: a local closure the constructor fills, over `seen`, which outlives the subscriber.
    let made = unsafe {
        zext_closure_replay_sample(
            &mut callback,
            Some(on_replayed),
            Some(on_replay_drop),
            &*seen as *const ReplaySeen as *mut c_void,
        )
    };
    assert_eq!(made, Z_OK, "closure_replay_sample");
    let mut owned: zext_owned_replay_subscriber_t = unsafe { core::mem::zeroed() };
    // SAFETY: a live session; the storage is kept in the `Replay` until the subscriber is
    // dropped; the receiver is moved in; `seen` outlives the subscriber.
    let rc = unsafe {
        zext_replay_subscriber_new_in(
            &mut owned,
            at,
            len,
            far.session(),
            z_view_keyexpr_loan(&key),
            REPLAY_SUFFIX.as_ptr(),
            zext_e2e_receiver_move(&mut rx),
            zext_closure_replay_sample_move(&mut callback),
            &options,
        )
    };
    stated(
        "replay_subscriber_new",
        rc,
        &[
            Z_OK,
            Z_ERR_NULL,
            Z_EINVAL,
            Z_ERR_SESSION_CLOSED,
            Z_ERR_CONFIG_INVALID_VALUE,
            ZEXT_ERR_UNSUPPORTED,
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
        ],
    );
    // SAFETY: `rx` is the receiver's slot, which the door took.
    assert!(
        !unsafe { zext_internal_e2e_receiver_check(&rx) },
        "replay_subscriber_new left the receiver"
    );
    let holds = unsafe { zext_internal_replay_subscriber_check(&owned) };
    assert_eq!(
        holds,
        rc == Z_OK,
        "replay_subscriber_new answered {rc} and holds a subscriber: {holds}"
    );
    if len < size || slot_count == 0 || depth == 0 || progress_ms == 0 || round_ms == 0 {
        assert_ne!(
            rc, Z_OK,
            "replay_subscriber_new with no publisher, storage too short, or a depth or a deadline of 0"
        );
    }
    if rc != Z_OK {
        assert_eq!(
            seen.drops.get(),
            1,
            "a refused replay subscriber did not run its drop(context) once"
        );
        return None;
    }
    Some(Replay {
        owned,
        seen,
        _storage: storage,
    })
}

fn replay_read(replay: &Replay) {
    // SAFETY: a live subscriber; `counts` is writable.
    unsafe {
        let loaned = zext_replay_subscriber_loan(&replay.owned);
        assert_eq!(
            zext_replay_subscriber_poll(loaned),
            Z_OK,
            "replay_subscriber_poll"
        );
        let phase = zext_replay_subscriber_get_phase(loaned);
        assert!(
            phase <= ZEXT_REPLAY_ROUND_LIVE,
            "a replay subscriber in phase {phase}"
        );
        let mut counts: zext_replay_subscriber_counts_t = core::mem::zeroed();
        counts.struct_size = core::mem::size_of::<zext_replay_subscriber_counts_t>();
        assert_eq!(
            zext_replay_subscriber_get_counts(loaned, &mut counts),
            Z_OK,
            "replay_subscriber_get_counts"
        );
    }
}

fn replay_drop(mut replay: Replay) {
    // SAFETY: the subscriber this input made, dropped twice: the second does nothing.
    unsafe {
        zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut replay.owned));
        assert_eq!(
            replay.seen.drops.get(),
            1,
            "a replay subscriber's drop did not run its drop(context)"
        );
        let loaned = zext_replay_subscriber_loan(&replay.owned);
        assert_eq!(
            zext_replay_subscriber_get_phase(loaned),
            ZEXT_REPLAY_NO_SUBSCRIBER,
            "a dropped replay subscriber has a phase"
        );
        assert_eq!(
            zext_replay_subscriber_poll(loaned),
            Z_ERR_NULL,
            "a dropped replay subscriber was polled"
        );
        zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut replay.owned));
        assert_eq!(
            replay.seen.drops.get(),
            1,
            "a second drop ran the drop(context) again"
        );
    }
}

fuzz_target!(|data: &[u8]| {
    // SAFETY: no declarations.
    let mut far = unsafe {
        FarEnd::open(
            &mut [],
            &[
                (c"targeted-query", c"on"),
                (c"replay-reply-shape", c"frame-per-sample"),
                (c"replay-live-before-answer", c"hold-back"),
            ],
        )
    };
    let mut asked: Vec<Box<Asked>> = Vec::new();
    let mut replay: Option<Replay> = None;

    for unit in units(data) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        let mut a = Reader::new(rest);
        match op % 10 {
            0 => far.message(rest, (op / 10) % 2 == 0),
            1 => far.raw(rest),
            2 => far.advance(u64::from(a.u16())),
            3..=5 if asked.len() < GETS => {
                let one = Box::new(Asked::default());
                match op % 10 {
                    3 => get(&far, &one, &mut a),
                    4 => liveliness_get(&far, &one, &mut a),
                    _ => get_to_peer(&far, &one, &mut a),
                }
                asked.push(one);
            }
            3..=5 => {}
            6 if replay.is_none() => replay = replay_new(&far, &mut a),
            6 => {}
            7 => {
                if let Some(replay) = &replay {
                    replay_read(replay);
                }
            }
            8 => {
                if let Some(made) = replay.take() {
                    replay_drop(made);
                }
            }
            _ => far.step(),
        }
    }

    if let Some(made) = replay.take() {
        replay_drop(made);
    }
    // SAFETY: no declarations.
    unsafe { far.close(&mut []) };
    for one in &asked {
        assert_eq!(
            one.drops.get(),
            1,
            "a get's drop ran {} times by the session's close",
            one.drops.get()
        );
        assert!(
            one.ends.get() <= 1,
            "a get's end was told {} times",
            one.ends.get()
        );
    }
});
