// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many locked instructions a put costs the thread that makes it in a build of one thread
//! (`single-thread`): the processor is asked to trap after each instruction of the puts, and each
//! that is about to run is read for the bus lock (the `lock` prefix, or an exchange with memory,
//! which holds it with no prefix). Zenoh-pico's single-threaded library runs none, as each of its
//! mutex calls is nothing there (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
//! `static inline z_result_t _z_transport_tx_mutex_lock(`).
//!
//! The puts are made in an open batch window, so what is counted is what every message pays: the
//! write of a batch, which reaches the program's transport and its lock, is outside them. A put of
//! bytes the library copies takes a block for them too, and a call of a handle several threads may
//! share pays for the handle's lock: both are counted beside them.
//!
//! A library of one thread is entered by one thread at a time, so one test of this file enters it.

// The two sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "single-thread",
    target_os = "linux",
    target_arch = "x86_64"
))]

use std::arch::asm;
use std::backtrace::Backtrace;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::ops::Range;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::Once;

use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_loaned_session_t, z_owned_bytes_t, z_owned_publisher_t,
    z_publisher_loan, z_publisher_put, z_publisher_put_options_default, z_session_loan,
    z_timestamp_new, zp_batch_start, zp_batch_stop, Z_OK,
};

use wz_capi_pico::platform::z_bytes_from_static_buf;

use crate::heard_publisher::{on_a_heard_publisher, put, without_arguments, Heard, PAYLOAD, PUTS};
use crate::streams::delivering;

/// The most locked instructions `PUTS` puts of one open window may run, as zenoh-pico built for one
/// thread runs: none. Every word such a put reaches is the library's calls' alone.
const MOST_IN_A_BATCH: usize = 0;

/// The most the same puts may run sent alone, each with the pass that follows it: those on the words
/// the program's own threads reach beside the library's calls, which are its transport's table (two
/// takes and two let-goes), its links' wakes (two) and its time base (two).
const MOST_SENT_ALONE: usize = 8 * PUTS;

/// The most `PUTS` puts of one open window may run whose bytes the library copies: none. The block
/// the copy lies in, its count and the pools it comes from are the library's calls' alone, whatever
/// handle several threads may call the library has.
const MOST_COPIED: usize = 0;

/// The most `PUTS` puts of one open window may run, each with a time of the session's asked for it:
/// none. The clock's last stamp is the library's calls' alone.
const MOST_TIMED: usize = 0;

/// The most a run keeps the places of.
const MOST_KEPT: usize = 1024;

/// The trap flag of the processor's flags: a trap after every instruction.
const TRAP: u64 = 0x100;

std::thread_local! {
    /// How many instructions the thread's window ran.
    static STEPS: Cell<usize> = const { Cell::new(0) };
    /// Where the locked ones it is about to run lie, as each is met.
    static LOCKED: RefCell<Vec<(usize, Option<Backtrace>)>> = const { RefCell::new(Vec::new()) };
    /// Where the instructions of this executable lie, whose places are kept with their frames.
    static OWN: RefCell<Range<usize>> = const { RefCell::new(0..0) };
}

/// Whether the instruction at `at` locks the bus for a word of memory.
///
/// # Safety
/// An instruction lies at `at`, about to run.
unsafe fn is_locked(at: usize) -> bool {
    // SAFETY: the caller's: the bytes read are the instruction's own, each read only where the
    // ones before it say the instruction goes on.
    let byte = |offset: usize| unsafe { (at as *const u8).wrapping_add(offset).read() };
    let mut next = 0;
    loop {
        match byte(next) {
            0xf0 => return true,
            0x26 | 0x2e | 0x36 | 0x3e | 0x64 | 0x65 | 0x66 | 0x67 | 0xf2 | 0xf3 => next += 1,
            _ => break,
        }
    }
    // A REX prefix lies last, before the operation.
    if byte(next) & 0xf0 == 0x40 {
        next += 1;
    }
    // An exchange of a register and memory: with a register at both ends it locks nothing.
    matches!(byte(next), 0x86 | 0x87) && byte(next + 1) >> 6 != 0b11
}

/// The trap after an instruction of the window: the next one is counted and read.
unsafe extern "C" fn trapped(
    _signal: libc::c_int,
    _info: *mut libc::siginfo_t,
    context: *mut c_void,
) {
    // SAFETY: the kernel hands a handler of this kind the context it stopped.
    let context = unsafe { &*context.cast::<libc::ucontext_t>() };
    let at = usize::try_from(context.uc_mcontext.gregs[libc::REG_RIP as usize]).unwrap_or(0);
    STEPS.with(|steps| steps.set(steps.get() + 1));
    // What the sender's link hands the other session inside the sender's own send is that session's.
    // SAFETY: the thread stopped before the instruction at its instruction pointer.
    if !delivering() && unsafe { is_locked(at) } {
        // The frames are read only from this executable's own code, which holds no lock of the
        // allocator's or of the loader's that reading them takes.
        let own = OWN.with(|own| own.borrow().contains(&at));
        let trace = own.then(Backtrace::force_capture);
        LOCKED.with(|locked| {
            let mut locked = locked.borrow_mut();
            if locked.len() < MOST_KEPT {
                locked.push((at, trace));
            }
        });
    }
}

/// Where this executable's instructions lie in the process.
fn own_instructions() -> Range<usize> {
    let here = own_instructions as fn() -> Range<usize> as usize;
    let maps = std::fs::read_to_string("/proc/self/maps").expect("the process's map");
    maps.lines()
        .filter_map(|line| {
            let (from, to) = line.split_whitespace().next()?.split_once('-')?;
            let from = usize::from_str_radix(from, 16).ok()?;
            Some(from..usize::from_str_radix(to, 16).ok()?)
        })
        .find(|span| span.contains(&here))
        .expect("the span of this function")
}

/// Run `f` a trap an instruction: how many ran, and where each locked one lies.
fn stepped(f: impl FnOnce()) -> (usize, Vec<(usize, Option<Backtrace>)>) {
    OWN.with(|own| *own.borrow_mut() = own_instructions());
    STEPS.with(|steps| steps.set(0));
    LOCKED.with(|locked| {
        let mut locked = locked.borrow_mut();
        locked.clear();
        // The handler keeps its places in memory taken here.
        locked.reserve(MOST_KEPT);
    });
    // Set once and kept: another test's window may be open as this one ends.
    static HANDLED: Once = Once::new();
    HANDLED.call_once(|| {
        // SAFETY: zeroed is a valid `sigaction`, whose handler is set to one of its kind.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = trapped as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO;
        // SAFETY: an action of this frame, and no place for the one before it.
        let set = unsafe { libc::sigaction(libc::SIGTRAP, &action, std::ptr::null_mut()) };
        assert_eq!(set, 0, "the trap's handler is set");
    });
    // SAFETY: the thread's flags are read, one bit of them set and written back, on its stack.
    unsafe {
        asm!("pushfq", "or qword ptr [rsp], {trap}", "popfq", trap = const TRAP);
    }
    f();
    // SAFETY: as above, the bit cleared: no instruction after these traps.
    unsafe {
        asm!("pushfq", "and qword ptr [rsp], {rest}", "popfq", rest = const !(TRAP as i64));
    }
    let locked = LOCKED.with(|locked| std::mem::take(&mut *locked.borrow_mut()));
    (STEPS.with(Cell::get), locked)
}

/// One function the thread was in, and the source file its line lies in.
struct Frame {
    name: String,
    file: String,
}

/// The functions the thread was in at `trace`'s trap, the innermost first, without the atomic
/// operations themselves.
fn frames(trace: &Backtrace) -> Vec<Frame> {
    let mut frames: Vec<Frame> = Vec::new();
    for line in trace.to_string().lines().map(str::trim) {
        if let Some(file) = line.strip_prefix("at ") {
            if let Some(frame) = frames.last_mut() {
                frame.file = file.to_owned();
            }
        } else if let Some((_, name)) = line.split_once(": ") {
            frames.push(Frame {
                name: without_arguments(name),
                file: String::new(),
            });
        }
    }
    // The handler's own frames, and the kernel's return from it, come before the thread's.
    let past = frames
        .iter()
        .position(|frame| frame.name.rsplit("::").next() == Some("trapped"))
        .map_or(0, |handler| handler + 2);
    frames
        .into_iter()
        .skip(past)
        .filter(|frame| !frame.name.contains("atomic_") && !frame.name.contains("sync::atomic::"))
        .collect()
}

/// Where a locked instruction ran: the innermost functions the thread was in, or the address alone
/// of one outside this executable.
fn place((at, trace): &(usize, Option<Backtrace>)) -> String {
    trace.as_ref().map_or_else(
        || format!("{at:#x}, outside this executable"),
        |trace| {
            let names: Vec<String> = frames(trace)
                .into_iter()
                .take(5)
                .map(|frame| frame.name)
                .collect();
            names.join(" <- ")
        },
    )
}

/// Whether the library ran the instruction for its own work: not the program, its transport and
/// its time base among it, and not a debug build's check, which takes a flag with an exchange to
/// refuse a second thread where a build without its checks takes it with a store
/// (`wz_host_sync::Flag`). Told by the innermost source file of this workspace, not by a name: a
/// function the compiler inlined may be named without its crate, and the first name with one is then
/// a caller's.
fn is_the_librarys((_, trace): &(usize, Option<Backtrace>)) -> bool {
    let Some(trace) = trace else {
        return true;
    };
    let frames = frames(trace);
    // A file of this crate is named from its own directory, which the test runs in, and one of
    // another crate of the workspace by its whole path.
    let ours = frames
        .iter()
        .map(|frame| frame.file.as_str())
        .find(|file| file.starts_with("./") || file.contains("crates/wz-"));
    !ours.is_some_and(|file| {
        file.starts_with("./tests/")
            || file.contains("crates/wz-capi-pico/tests/")
            || (cfg!(debug_assertions) && file.contains("crates/wz-host-sync/src/raw.rs"))
    })
}

/// Each place locked instructions ran at, with how many a message, the most first.
fn places(locked: &[(usize, Option<Backtrace>)]) -> String {
    let mut by_place: BTreeMap<String, usize> = BTreeMap::new();
    for one in locked {
        *by_place.entry(place(one)).or_default() += 1;
    }
    let mut by_count: Vec<_> = by_place.into_iter().collect();
    by_count.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.0.cmp(&other.0)));
    by_count
        .iter()
        .map(|(place, count)| format!("{:>6.2}  {place}", *count as f64 / PUTS as f64))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The counter reads what it says: an atomic addition, one taken away and an exchange are one
/// locked instruction each, and a load, a store and an exchange of two registers are none. Turned
/// red by a reading of an instruction that misses the prefix behind another, the exchange that
/// carries none, or one that takes an exchange of registers for one of memory (`is_locked`).
#[test]
fn a_window_counts_its_locked_instructions_alone() {
    let _program = crate::programs::admit();
    let word = AtomicUsize::new(1);
    let small = AtomicU16::new(1);
    let (steps, locked) = stepped(|| {
        let _ = std::hint::black_box(word.fetch_add(2, Ordering::Relaxed));
        small.fetch_sub(1, Ordering::Relaxed);
        let _ = std::hint::black_box(word.swap(4, Ordering::Relaxed));
    });
    assert_eq!(locked.len(), 3, "of {steps} steps:\n{}", places(&locked));
    let (steps, locked) = stepped(|| {
        let held = std::hint::black_box(word.load(Ordering::Relaxed));
        word.store(held + 1, Ordering::Relaxed);
        // SAFETY: two registers of this block are exchanged, and nothing else.
        unsafe {
            asm!("xchg {one}, {other}", one = inout(reg) held => _, other = inout(reg) steps => _);
        }
    });
    assert!(steps > 0, "CONTROL: the window's instructions trap");
    assert_eq!(locked.len(), 0, "{}", places(&locked));
}

/// The library's locked instructions in `run`, a window of this thread's. The places of the ones left
/// out as the program's are written out, so that one of the library's among them is seen.
fn sender_locks(run: impl FnOnce()) -> (usize, Vec<(usize, Option<Backtrace>)>) {
    let (steps, locked) = stepped(run);
    let (locked, left_out): (Vec<_>, Vec<_>) = locked.into_iter().partition(is_the_librarys);
    println!("left out as the program's:\n{}", places(&left_out));
    (steps, locked)
}

/// Fail, naming each place, when `PUTS` calls ran more than `most` locked instructions in all.
fn at_most(what: &str, most: usize, (steps, locked): &(usize, Vec<(usize, Option<Backtrace>)>)) {
    let per_call = places(locked);
    println!(
        "{what}: {:.2} locked instructions a call, of {}\n{per_call}",
        locked.len() as f64 / PUTS as f64,
        steps / PUTS
    );
    assert!(
        *steps > PUTS,
        "CONTROL: the window's instructions trap ({what})"
    );
    assert!(
        locked.len() <= most,
        "{what}: {} locked instructions in {PUTS} calls, past {most}:\n{per_call}",
        locked.len()
    );
}

/// A put of the publisher's whose bytes the library copies into a block of its own.
///
/// # Safety
/// `publisher` is live.
unsafe fn put_copied(publisher: &z_owned_publisher_t) {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut payload, PAYLOAD.as_ptr(), PAYLOAD.len()),
        Z_OK
    );
    assert_eq!(
        z_publisher_put(
            z_publisher_loan(publisher),
            z_bytes_move(&mut payload),
            std::ptr::null()
        ),
        Z_OK,
        "the put is taken"
    );
}

/// A put of the publisher's that carries a time of `session`'s, asked for it.
///
/// # Safety
/// `session` and `publisher` are live, and the publisher is the session's.
unsafe fn put_timed(session: *const z_loaned_session_t, publisher: &z_owned_publisher_t) {
    let mut time = std::mem::zeroed();
    assert_eq!(z_timestamp_new(&mut time, session), Z_OK, "a time is given");
    let mut options = std::mem::zeroed();
    z_publisher_put_options_default(&mut options);
    options.timestamp = &mut time;
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    z_bytes_from_static_buf(&mut payload, PAYLOAD.as_ptr(), PAYLOAD.len());
    assert_eq!(
        z_publisher_put(
            z_publisher_loan(publisher),
            z_bytes_move(&mut payload),
            &options
        ),
        Z_OK,
        "the put is taken"
    );
}

/// What a put costs the thread that makes it in locked instructions, in an open batch window
/// ([`MOST_IN_A_BATCH`], [`MOST_COPIED`] when the library copies its bytes, and [`MOST_TIMED`] when
/// the program asks a time for each) and alone, sent to its transport with the pass that follows it
/// ([`MOST_SENT_ALONE`]). CONTROL: every put is heard once, and the windows' instructions are
/// counted. Turned red by a lock of threads, a read-modify-write or a full fence on the path of a
/// put; the message names each place.
#[test]
fn a_put_locks_no_word_but_those_the_programs_threads_reach() {
    let _program = crate::programs::admit();
    let (batched, copied, timed, alone) = on_a_heard_publisher(|pair| {
        let in_a_window = |put: &dyn Fn(&z_owned_publisher_t)| {
            let mut locks = (0, Vec::new());
            let puts = || {
                // SAFETY: the pair's session and publisher are live, on this thread.
                unsafe {
                    assert_eq!(zp_batch_start(z_session_loan(&**pair.sender)), Z_OK);
                    locks = sender_locks(|| {
                        for _ in 0..PUTS {
                            put(pair.publisher);
                        }
                    });
                    assert_eq!(zp_batch_stop(z_session_loan(&**pair.sender)), Z_OK);
                }
            };
            pair.until_heard(PUTS, puts, Heard::sender_pass);
            locks
        };
        // SAFETY: as above, of each.
        let batched = in_a_window(&|publisher| unsafe { put(publisher) });
        let copied = in_a_window(&|publisher| unsafe { put_copied(publisher) });
        let timed = in_a_window(&|publisher| unsafe {
            put_timed(z_session_loan(&**pair.sender), publisher)
        });
        let alone = sender_locks(|| {
            for _ in 0..PUTS {
                // SAFETY: as above.
                unsafe { put(pair.publisher) };
                pair.sender_pass();
            }
        });
        pair.until_heard(PUTS, || (), Heard::sender_pass);
        (batched, copied, timed, alone)
    });
    at_most("in an open window", MOST_IN_A_BATCH, &batched);
    at_most("in an open window, its bytes copied", MOST_COPIED, &copied);
    at_most(
        "in an open window, a time asked for each",
        MOST_TIMED,
        &timed,
    );
    at_most("sent alone", MOST_SENT_ALONE, &alone);
}

/// What a call of a handle several threads may share costs in locked instructions: its own lock's
/// take and let-go, whether it is answered or refused with a reason the program then drops: the
/// reason is a sentence of the image. Turned red by one lock more on the path, a reason in a block of
/// the pools among them.
#[cfg(all(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "message-payload"
))]
#[test]
fn a_call_of_a_shared_handle_locks_its_own_lock_alone() {
    use std::ffi::CString;

    use wz_capi_pico::e2e_sender::*;
    use wz_capi_pico::result::Z_EINVAL;
    use wz_capi_pico::{z_owned_string_t, z_string_drop, z_string_move};

    use super::ext_handles_across_threads::{PROFILE, VALUES};

    let _program = crate::programs::admit();
    let profile = CString::new(PROFILE).expect("no NUL");
    let values = CString::new(VALUES).expect("no NUL");
    // SAFETY: the sender, its frame and its refusal are this test's own, on this thread.
    unsafe {
        let mut tx: zext_owned_e2e_sender_t = std::mem::zeroed();
        let rc = zext_e2e_sender_new(
            &mut tx,
            profile.as_ptr(),
            values.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        assert_eq!(rc, Z_OK, "the sender is made");
        let mut frame = [0_u8; 64];
        let mut protect = |stream: usize, reason: *mut z_owned_string_t| {
            zext_e2e_sender_protect(
                zext_e2e_sender_loan(&tx),
                stream,
                PAYLOAD.as_ptr(),
                PAYLOAD.len(),
                frame.as_mut_ptr(),
                frame.len(),
                &mut 0,
                &mut 0,
                reason,
            )
        };
        let sent = sender_locks(|| {
            for _ in 0..PUTS {
                assert_eq!(protect(0, std::ptr::null_mut()), Z_OK);
            }
        });
        let refused = sender_locks(|| {
            for _ in 0..PUTS {
                let mut reason: z_owned_string_t = std::mem::zeroed();
                assert_eq!(protect(usize::MAX, &mut reason), Z_EINVAL);
                z_string_drop(z_string_move(&mut reason));
            }
        });
        at_most("a frame of a shared sender", 2 * PUTS, &sent);
        at_most("a frame refused with a reason", 2 * PUTS, &refused);
        zext_e2e_sender_drop(zext_e2e_sender_move(&mut tx));
    }
}
