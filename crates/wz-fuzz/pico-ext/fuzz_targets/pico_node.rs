// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node's own instruments, which are the process's: the clocks a program registers
//! (`zext_clock_*`), the event ring (`zext_event_*`) and the checkpoint supervisor that feeds a
//! hardware watchdog (`zext_supervision_*`), driven in the order and with the arguments the fuzzer
//! writes, the clocks answering times it writes and the supervisor's hook calling back into its
//! doors.
//!
//! Input: the operations, each a unit behind its two-byte little-endian length whose first byte
//! chooses it and whose rest are its arguments:
//!
//! | op % 12 | operation |
//! |---------|-----------|
//! | 0       | register a clock (at most `CLOCKS`), which answers the seconds (eight bytes) and nanoseconds (four) that follow, or that it cannot say when the byte after is odd |
//! | 1       | unregister handle `arg` (four bytes), one this input registered when the byte after is even |
//! | 2       | report clock event `arg` (one byte) |
//! | 3       | write an event: level (one byte), source (two, below the library's), the rest as integers |
//! | 4       | read the next event into a struct whose size is cut by `arg` (one byte) and integers of capacity `arg` (one byte, modulo 9) |
//! | 5       | release the events before the cursor, or before a number `arg` (eight bytes) when the first byte is odd |
//! | 6       | start checkpoint `arg` (one byte) with a timeout (four bytes) |
//! | 7       | feed checkpoint `arg` |
//! | 8       | stop checkpoint `arg` |
//! | 9       | check the deadlines, the hook stopping its checkpoint from inside when the byte after is odd |
//! | 10      | set the hook, or clear it (bit 0 of the next byte) |
//! | 11      | let two milliseconds of the monotonic clock pass (at most `WAITS` an input) |
//!
//! Held beside not crashing: each door answers a code its documentation states, and the one its
//! arguments call for where the documentation names one (a clock event no constant names, a null
//! clock, a checkpoint there is none of, a timeout of 0 or past 2^31 - 1, a stop of the checkpoint
//! whose hook runs); a read into a struct short of the event's is refused with the cursor where it
//! was; a read the cursor does not move past is one that found nothing; a record is one the
//! program wrote, in the order it wrote them, with the integers it wrote and no more than it wrote,
//! or one of the library's at the library's level; the hook runs for a checkpoint that is expiring,
//! which it cannot stop, and that is expired or armed again once the check returns; the supervisor
//! is healthy exactly when a checkpoint is supervised and every supervised one is armed.
//!
//! Every input leaves the instruments as it found them: its clocks unregistered, its checkpoints
//! stopped, the hook cleared and the ring read to its end and released. The ring is the process's
//! instruments', which the process's first object opens: the target makes one config before the
//! first input, as a program does before it calls a door of the log.

#![no_main]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::Once;
use std::time::{Duration, Instant};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::clock_source::*;
use wz_capi_pico::closures::{
    zext_closure_supervision, zext_closure_supervision_move, zext_owned_closure_supervision_t,
    zext_supervision_expiry_t as Lent,
};
use wz_capi_pico::event_log::*;
use wz_capi_pico::result::{
    ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK,
};
use wz_capi_pico::supervision::*;
use wz_fuzz_pico_ext::{stated, Reader};
use wz_host_test_support::fed_input::units;

/// Make a config and drop it once for the process: its first object, which opens the ring.
fn first_object() {
    static MADE: Once = Once::new();
    MADE.call_once(|| {
        let mut config = std::mem::MaybeUninit::<wz_capi_pico::z_owned_config_t>::uninit();
        // SAFETY: `config` is writable; made, it is dropped once.
        unsafe {
            assert_eq!(wz_capi_pico::z_config_default(config.as_mut_ptr()), Z_OK);
            let mut config = config.assume_init();
            wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut config));
        }
    });
}

/// The most clocks one input registers.
const CLOCKS: usize = 8;
/// The most waits one input makes, so an input runs in a bounded time.
const WAITS: usize = 3;
/// The integers a read is given room for at most.
const ARGS: usize = 8;

/// What a clock this input registered answers.
#[derive(Default)]
struct Clock {
    secs: Cell<u64>,
    nanos: Cell<u32>,
    says: Cell<bool>,
    /// How many registrations of it the library let go of.
    drops: Cell<usize>,
}

unsafe extern "C" fn drop_clock(context: *mut c_void) {
    let clock = &*(context as *const Clock);
    clock.drops.set(clock.drops.get() + 1);
}

/// How many registrations of `clocks` the library let go of.
fn let_go(clocks: &[Clock]) -> usize {
    clocks.iter().map(|clock| clock.drops.get()).sum()
}

unsafe extern "C" fn read_clock(secs: *mut u64, nanos: *mut u32, context: *mut c_void) -> i8 {
    let clock = &*(context as *const Clock);
    if !clock.says.get() {
        return 1;
    }
    *secs = clock.secs.get();
    *nanos = clock.nanos.get();
    0
}

/// What the supervisor's hook does and saw.
#[derive(Default)]
struct Hook {
    stop_inside: Cell<bool>,
    ran: RefCell<Vec<u8>>,
}

unsafe extern "C" fn on_expiry(expiry: *const Lent, context: *mut c_void) {
    let hook = &*(context as *const Hook);
    let expiry = &*expiry.cast::<zext_supervision_expiry_t>();
    assert_eq!(
        expiry.struct_size,
        core::mem::size_of::<zext_supervision_expiry_t>(),
        "the expiry the hook is lent names its own size"
    );
    let checkpoint = expiry.checkpoint;
    let state = state_of(checkpoint);
    assert_eq!(
        state,
        Some(ZEXT_SUPERVISION_EXPIRING),
        "the hook ran for checkpoint {checkpoint}, whose state is {state:?}, not expiring"
    );
    if hook.stop_inside.get() {
        let rc = zext_supervision_stop(checkpoint);
        assert_eq!(
            rc, Z_ERR_GENERIC,
            "supervision_stop of checkpoint {checkpoint} from inside its own hook answered {rc}"
        );
    }
    hook.ran.borrow_mut().push(checkpoint);
}

/// An event this input wrote, as the ring was handed it.
struct Written {
    level: u8,
    source: u16,
    args: Vec<u64>,
}

/// The ring as this input reads it: its cursor, and the events written that a read may still find,
/// from `next` on; `ours` once what an input before this one left has been read past.
struct Ring {
    cursor: u64,
    written: Vec<Written>,
    next: usize,
    ours: bool,
}

fuzz_target!(|data: &[u8]| {
    first_object();
    let mut ring = Ring {
        cursor: 0,
        written: Vec::new(),
        next: 0,
        ours: false,
    };
    // Whatever an input before this one left in the ring is read past first.
    drain(&mut ring);
    ring.ours = true;

    let clocks: Box<[Clock; CLOCKS]> = Box::default();
    let mut handles: Vec<u32> = Vec::new();
    let mut registered = 0usize;
    let hook = Box::new(Hook::default());
    let mut waits = 0;

    for unit in units(data) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        let mut a = Reader::new(rest);
        match op % 12 {
            0 => {
                if handles.len() == CLOCKS {
                    continue;
                }
                let clock = &clocks[handles.len()];
                clock.secs.set(a.u64());
                clock.nanos.set(a.u32());
                clock.says.set(a.u8() & 1 == 0);
                let mut handle = u32::MAX;
                // SAFETY: `clock` outlives its registration, which the input withdraws below.
                let rc = unsafe {
                    zext_clock_source_register(
                        &mut handle,
                        Some(read_clock),
                        Some(drop_clock),
                        clock as *const Clock as *mut c_void,
                    )
                };
                stated("clock_source_register", rc, &[Z_OK, Z_ERR_OVERFLOW]);
                registered += 1;
                if rc == Z_OK {
                    assert!(
                        !handles.contains(&handle),
                        "clock_source_register gave handle {handle} twice"
                    );
                    handles.push(handle);
                }
            }
            1 => {
                let other = a.u32();
                let handle = if a.u8() & 1 == 0 && !handles.is_empty() {
                    handles[other as usize % handles.len()]
                } else {
                    other
                };
                // A number the input made up may be a handle it was given: what is refused is
                // one the door gave nobody, and every clock given is withdrawn at the end.
                let given = handles.iter().position(|held| *held == handle);
                let rc = zext_clock_source_unregister(handle);
                assert_eq!(
                    rc,
                    if given.is_some() { Z_OK } else { Z_EINVAL },
                    "clock_source_unregister: handle {handle} (given: {})",
                    given.is_some()
                );
                if let Some(at) = given {
                    handles.remove(at);
                }
                assert_eq!(
                    let_go(&clocks[..]) + handles.len(),
                    registered,
                    "a clock is let go of once: refused, or unregistered"
                );
            }
            2 => {
                let event = a.u8();
                let rc = zext_clock_report(event);
                let named = matches!(
                    event,
                    ZEXT_CLOCK_SYNC_ACQUIRED | ZEXT_CLOCK_SYNC_LOST | ZEXT_CLOCK_HOLDOVER_EXPIRED
                );
                assert_eq!(
                    rc,
                    if named { Z_OK } else { Z_EINVAL },
                    "clock_report: event {event}"
                );
            }
            3 => {
                let level = a.u8();
                let source = a.u16() % ZEXT_EVENT_SOURCE_LIBRARY;
                let args: Vec<u64> = a
                    .rest()
                    .chunks(8)
                    .map(|c| {
                        let mut word = [0u8; 8];
                        word[..c.len()].copy_from_slice(c);
                        u64::from_le_bytes(word)
                    })
                    .collect();
                // SAFETY: `args` is readable for its length.
                let rc = unsafe {
                    zext_event_emit(
                        level,
                        source,
                        if args.is_empty() {
                            core::ptr::null()
                        } else {
                            args.as_ptr()
                        },
                        args.len(),
                    )
                };
                stated("event_emit", rc, &[Z_OK, Z_ERR_OVERFLOW]);
                if rc == Z_OK {
                    ring.written.push(Written {
                        level,
                        source,
                        args,
                    });
                }
            }
            4 => {
                let short = usize::from(a.u8());
                let capacity = usize::from(a.u8()) % (ARGS + 1);
                read(&mut ring, short, capacity);
            }
            5 => {
                let upto = if a.u8() & 1 == 1 {
                    a.u64()
                } else {
                    ring.cursor
                };
                assert_eq!(zext_event_advance(upto), Z_OK, "event_release");
            }
            6 => {
                let checkpoint = a.u8();
                let timeout_ms = a.u32();
                let exists = state_of(checkpoint).is_some();
                let rc = zext_supervision_start(checkpoint, timeout_ms);
                let valid = exists && timeout_ms != 0 && timeout_ms <= 2_147_483_647;
                assert_eq!(
                    rc,
                    if valid { Z_OK } else { Z_EINVAL },
                    "supervision_start: checkpoint {checkpoint} (exists: {exists}), timeout {timeout_ms}"
                );
            }
            7 => {
                let checkpoint = a.u8();
                let exists = state_of(checkpoint).is_some();
                let rc = zext_supervision_feed(checkpoint);
                assert_eq!(
                    rc,
                    if exists { Z_OK } else { Z_EINVAL },
                    "supervision_feed: checkpoint {checkpoint}"
                );
            }
            8 => {
                let checkpoint = a.u8();
                let exists = state_of(checkpoint).is_some();
                let rc = zext_supervision_stop(checkpoint);
                assert_eq!(
                    rc,
                    if exists { Z_OK } else { Z_EINVAL },
                    "supervision_stop: checkpoint {checkpoint}, no hook running"
                );
            }
            9 => {
                hook.stop_inside.set(a.u8() & 1 == 1);
                hook.ran.borrow_mut().clear();
                assert_eq!(zext_supervision_check(), Z_OK, "supervision_check");
                for &checkpoint in hook.ran.borrow().iter() {
                    let state = state_of(checkpoint);
                    assert!(
                        matches!(
                            state,
                            Some(ZEXT_SUPERVISION_EXPIRED | ZEXT_SUPERVISION_ARMED)
                        ),
                        "checkpoint {checkpoint} is {state:?} once its hook ran and the check returned"
                    );
                }
                healthy();
            }
            10 => {
                let on = a.u8() & 1 == 0;
                let mut owned = zext_owned_closure_supervision_t {
                    context: core::ptr::null_mut(),
                    call: None,
                    drop: None,
                };
                // SAFETY: `hook` outlives the setting, which the input clears below; a null
                // closure clears the hook.
                let rc = unsafe {
                    if on {
                        assert_eq!(
                            zext_closure_supervision(
                                &mut owned,
                                Some(on_expiry),
                                None,
                                &*hook as *const Hook as *mut c_void,
                            ),
                            Z_OK,
                            "closure_supervision"
                        );
                        zext_supervision_set_callback(zext_closure_supervision_move(&mut owned))
                    } else {
                        zext_supervision_set_callback(core::ptr::null_mut())
                    }
                };
                assert_eq!(rc, Z_OK, "supervision_set_callback");
            }
            _ => {
                if waits < WAITS {
                    waits += 1;
                    let until = Instant::now() + Duration::from_millis(2);
                    while Instant::now() < until {
                        std::thread::sleep(Duration::from_micros(200));
                    }
                }
            }
        }
    }
    healthy();
    drain(&mut ring);

    // SAFETY: a null closure clears the hook.
    assert_eq!(
        unsafe { zext_supervision_set_callback(core::ptr::null_mut()) },
        Z_OK
    );
    let mut checkpoint = 0u8;
    while state_of(checkpoint).is_some() {
        assert_eq!(
            zext_supervision_stop(checkpoint),
            Z_OK,
            "supervision_stop at the end"
        );
        assert_eq!(state_of(checkpoint), Some(ZEXT_SUPERVISION_DISARMED));
        checkpoint = match checkpoint.checked_add(1) {
            Some(next) => next,
            None => break,
        };
    }
    healthy();
    for handle in handles {
        assert_eq!(
            zext_clock_source_unregister(handle),
            Z_OK,
            "clock_source_unregister at the end"
        );
    }
    assert_eq!(let_go(&clocks[..]), registered);
    drop(clocks);
    drop(hook);
});

/// The state of `checkpoint`, none for one the process does not watch.
fn state_of(checkpoint: u8) -> Option<zext_supervision_state_t> {
    let mut state = 99;
    // SAFETY: `state` is writable.
    let rc = unsafe { zext_supervision_get_state(checkpoint, &mut state) };
    if rc == Z_OK {
        return Some(state);
    }
    assert_eq!((rc, state), (Z_EINVAL, 0), "supervision_get_state");
    None
}

/// Hold the supervisor's health to its checkpoints' states.
fn healthy() {
    let mut supervised = 0usize;
    let mut armed = 0usize;
    let mut checkpoint = 0u8;
    loop {
        match state_of(checkpoint) {
            None => break,
            Some(ZEXT_SUPERVISION_DISARMED) => {}
            Some(ZEXT_SUPERVISION_ARMED) => {
                supervised += 1;
                armed += 1;
            }
            Some(ZEXT_SUPERVISION_EXPIRING | ZEXT_SUPERVISION_EXPIRED) => supervised += 1,
            Some(other) => panic!("supervision_state: {other} is no state the header names"),
        }
        checkpoint = match checkpoint.checked_add(1) {
            Some(next) => next,
            None => break,
        };
    }
    let want = if supervised == 0 {
        (ZEXT_ERR_NOT_FOUND, false)
    } else {
        (Z_OK, armed == supervised)
    };
    let mut health = true;
    // SAFETY: `health` is writable.
    let rc = unsafe { zext_supervision_get_healthy(&mut health) };
    assert_eq!(
        (rc, health),
        want,
        "supervision_healthy with {supervised} checkpoints supervised, {armed} of them armed"
    );
}

/// Read until the ring has nothing newer than the cursor, then release what was read.
fn drain(ring: &mut Ring) {
    // A ring holds a bounded number of events, and a lost read moves past every one it names.
    for _ in 0..1 << 16 {
        if !read(ring, 0, ARGS) {
            assert_eq!(zext_event_advance(ring.cursor), Z_OK, "event_release");
            return;
        }
    }
    panic!("event_read: the ring never came to its end");
}

/// One read into a struct `short` bytes short of the event's (none when 0) with room for
/// `capacity` integers: whether it found an event or a loss.
fn read(ring: &mut Ring, short: usize, capacity: usize) -> bool {
    let mut out = zext_event_t::default();
    out.struct_size = out
        .struct_size
        .saturating_sub(short % (out.struct_size + 1));
    let mut args = [0xA5A5_A5A5_A5A5_A5A5u64; ARGS];
    let before = ring.cursor;
    // SAFETY: the cursor, the struct and `capacity` integers of `args` are writable.
    let rc = unsafe {
        zext_event_read(
            &mut ring.cursor,
            &mut out,
            if capacity == 0 {
                core::ptr::null_mut()
            } else {
                args.as_mut_ptr()
            },
            capacity,
        )
    };
    if !short.is_multiple_of(core::mem::size_of::<zext_event_t>() + 1) {
        assert_eq!(
            rc, Z_EINVAL,
            "event_read into a struct short of the event's"
        );
        assert_eq!(ring.cursor, before, "a refused read moved the cursor");
        return false;
    }
    stated("event_read", rc, &[Z_OK, Z_ERR_NULL]);
    assert_eq!(rc, Z_OK, "event_read with every argument valid");
    match out.kind {
        ZEXT_EVENT_EMPTY => {
            assert_eq!(
                ring.cursor, before,
                "a read that found nothing moved the cursor"
            );
            false
        }
        ZEXT_EVENT_LOST => {
            assert!(
                ring.cursor > before,
                "a read of lost events did not move past them"
            );
            true
        }
        ZEXT_EVENT_RECORD => {
            assert!(
                ring.cursor > before,
                "a read of an event did not move past it"
            );
            assert!(
                out.sequence >= before,
                "event {} read from a cursor at {before}",
                out.sequence
            );
            let kept = usize::from(out.arg_count).min(capacity);
            if out.source >= ZEXT_EVENT_SOURCE_LIBRARY {
                assert_eq!(
                    out.level, ZEXT_EVENT_LEVEL_LIBRARY,
                    "an event of the library's source {} is at level {}",
                    out.source, out.level
                );
                return true;
            }
            if !ring.ours {
                return true;
            }
            let found = ring.written[ring.next..].iter().position(|w| {
                w.level == out.level
                    && w.source == out.source
                    && usize::from(out.arg_count) <= w.args.len()
                    && w.args[..kept] == args[..kept]
            });
            let Some(at) = found else {
                panic!(
                    "event_read: event {} (level {}, source {}, {} integers) is none this input \
                     wrote, in the order it wrote them",
                    out.sequence, out.level, out.source, out.arg_count
                );
            };
            ring.next += at + 1;
            true
        }
        other => panic!("event_read: {other} is no kind the header names"),
    }
}
