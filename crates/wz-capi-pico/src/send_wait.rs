// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program's wait until what it had its session send got as far as it asks
//! (`zext_session_send_wait`), and what was lost of it by then. zenoh-pico has no such call: its
//! `zp_batch_flush` writes the open batch and says nothing of what another thread's send holds, and none
//! of its calls says what a link lost. The capability `send-wait`; the wait is the engine's
//! (`wz_capi_coop::Session::send_wait`), its options read and its report written as structs the program
//! sized (`crate::sized_in`, `crate::sized`).
//!
//! No receiver tells this library how far its program read, so a wait for that is answered by who does
//! not tell, and never by a success nobody told of.

use core::mem::size_of;

#[cfg(any(feature = "multi-thread", feature = "config-drive"))]
use crate::result::ZEXT_ERR_NOT_DRIVE_THREAD;
use crate::result::{
    ZResult, ZEXT_ERR_SEND_LOST, ZEXT_ERR_SEND_NOT_TOLD, ZEXT_ERR_SEND_NOT_YET,
    ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK,
};
use crate::session::{engine_ref, session_handle, z_loaned_session_t, PicoSessionHandle};
use crate::sized::{sized_out, Out};
use crate::sized_in::{read_in, sized_in};

/// How far a wait waits (`zext_send_wait_options_t::level`).
pub type zext_send_wait_level_t = u8;
/// Until each link's socket, or the program's own transport, took the last byte.
pub const ZEXT_SEND_WAIT_WRITTEN: zext_send_wait_level_t = 0;
/// Until the program at each receiver took it.
pub const ZEXT_SEND_WAIT_TAKEN: zext_send_wait_level_t = 1;

/// What a wait does about a receiver that does not tell what it asks
/// (`zext_send_wait_options_t::where_not_told`).
pub type zext_send_wait_not_told_t = u8;
/// Wait for nothing and say so.
pub const ZEXT_SEND_WAIT_NOT_TOLD_REFUSE: zext_send_wait_not_told_t = 0;
/// Wait for it as [`ZEXT_SEND_WAIT_WRITTEN`] and count it.
pub const ZEXT_SEND_WAIT_NOT_TOLD_WRITTEN: zext_send_wait_not_told_t = 1;

/// How a program waits for what it had its session send (`zext_session_send_wait`): each member's zero
/// its default. Sized by the program: a later build appends its fields at the end. 32 bytes on every
/// target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_send_wait_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - size_of::<usize>()],
    /// `messages_lost` of the program's last report: what it holds is not told again.
    pub messages_lost_seen: u64,
    /// `messages_not_taken` of the program's last report, for [`ZEXT_SEND_WAIT_TAKEN`].
    pub messages_not_taken_seen: u64,
    /// How long, on the session's clock; 0 looks once.
    pub timeout_ms: u32,
    /// How far.
    pub level: zext_send_wait_level_t,
    /// What to do about a receiver that does not tell it.
    pub where_not_told: zext_send_wait_not_told_t,
    /// Zero.
    pub reserved: [u8; 2],
}

/// What a wait came to (`zext_session_send_wait`). Sized by the program. 32 bytes on every target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_send_wait_report_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero, as [`zext_send_wait_options_t::reserved_size`].
    pub reserved_size: [u8; 8 - size_of::<usize>()],
    /// What the session's links and groups lost since it opened, as the call ends.
    pub messages_lost: u64,
    /// What a receiver that tells was sent and did not take; none tells this library.
    pub messages_not_taken: u64,
    /// The receivers the call left waiting.
    pub receivers_waiting: u32,
    /// The receivers that do not tell what the call asked.
    pub receivers_not_told: u32,
}

// The layouts `zext/publication.h` declares, the same on every target.
const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(zext_send_wait_options_t, messages_lost_seen) == 8);
    assert!(offset_of!(zext_send_wait_options_t, messages_not_taken_seen) == 16);
    assert!(offset_of!(zext_send_wait_options_t, timeout_ms) == 24);
    assert!(offset_of!(zext_send_wait_options_t, level) == 28);
    assert!(offset_of!(zext_send_wait_options_t, where_not_told) == 29);
    assert!(offset_of!(zext_send_wait_options_t, reserved) == 30);
    assert!(size_of::<zext_send_wait_options_t>() == 32);
    assert!(offset_of!(zext_send_wait_report_t, messages_lost) == 8);
    assert!(offset_of!(zext_send_wait_report_t, messages_not_taken) == 16);
    assert!(offset_of!(zext_send_wait_report_t, receivers_waiting) == 24);
    assert!(offset_of!(zext_send_wait_report_t, receivers_not_told) == 28);
    assert!(size_of::<zext_send_wait_report_t>() == 32);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the default of every member.
sized_in!(unsafe zext_send_wait_options_t, reserved: [reserved_size, reserved]);

// SAFETY: `#[repr(C)]`, `struct_size` first.
sized_out!(unsafe zext_send_wait_report_t);

/// What a wait found as it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Found {
    lost: u64,
    not_taken: u64,
    waiting: usize,
    not_told: usize,
}

/// What the program's last report held, told to it no more.
#[derive(Clone, Copy, Debug)]
struct Seen {
    lost: u64,
    /// `None` for a wait that does not ask what the receivers took.
    not_taken: Option<u64>,
}

impl Found {
    /// The code of a wait that ended: what was lost, or not taken, past `seen` before what waits
    /// still, since what waits may get there yet and what was lost will not.
    fn code(self, seen: Seen) -> ZResult {
        let not_taken = seen.not_taken.is_some_and(|seen| self.not_taken > seen);
        if self.lost > seen.lost || not_taken {
            ZEXT_ERR_SEND_LOST
        } else if self.waiting != 0 {
            ZEXT_ERR_SEND_NOT_YET
        } else {
            Z_OK
        }
    }

    fn report(self) -> zext_send_wait_report_t {
        let count = |receivers| u32::try_from(receivers).unwrap_or(u32::MAX);
        zext_send_wait_report_t {
            struct_size: size_of::<zext_send_wait_report_t>(),
            reserved_size: [0; 8 - size_of::<usize>()],
            messages_lost: self.lost,
            messages_not_taken: self.not_taken,
            receivers_waiting: count(self.waiting),
            receivers_not_told: count(self.not_told),
        }
    }
}

/// The options at `options` with every value one this library has, or the code they are refused with.
///
/// # Safety
/// `options` is null or holds `struct_size` readable bytes.
unsafe fn options_at(
    options: *const zext_send_wait_options_t,
) -> Result<zext_send_wait_options_t, ZResult> {
    // SAFETY: the caller's.
    let options = unsafe { read_in(options)? };
    if options.reserved != [0; 2] || options.reserved_size.iter().any(|byte| *byte != 0) {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let named = matches!(options.level, ZEXT_SEND_WAIT_WRITTEN | ZEXT_SEND_WAIT_TAKEN)
        && matches!(
            options.where_not_told,
            ZEXT_SEND_WAIT_NOT_TOLD_REFUSE | ZEXT_SEND_WAIT_NOT_TOLD_WRITTEN
        );
    if named {
        Ok(options)
    } else {
        Err(Z_EINVAL)
    }
}

/// The wait of `handle`'s session for at most `timeout_ms`: how many links and groups hold something
/// still, or the code it is refused with.
fn written(handle: &PicoSessionHandle, timeout_ms: u32) -> Result<usize, ZResult> {
    let engine = engine_ref(handle);
    // The thread that hears a receiver is the one a callback runs on, whichever session's it is.
    // SAFETY: every session of this library is an `Engine`.
    let looks_once = timeout_ms == 0
        || cfg!(feature = "multi-thread") && unsafe { crate::session::Engine::is_in_any_call() };
    let timeout_ms = if looks_once { 0 } else { timeout_ms };
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    let waited = match handle.drive_thread.as_ref() {
        // A session the application drives is stepped on its drive thread alone, and never from
        // inside its own step or a call into its transport. A look steps nothing.
        Some(drive_thread) => {
            let timeout_ms = match drive_thread.refuses_step() {
                Some(ZEXT_ERR_NOT_DRIVE_THREAD) if timeout_ms != 0 => {
                    return Err(ZEXT_ERR_NOT_DRIVE_THREAD);
                }
                Some(_) => 0,
                None => timeout_ms,
            };
            engine.send_wait(timeout_ms, &|| {
                let _ = drive_thread.step(|| handle.drive.step_once(0));
            })
        }
        None => engine.send_wait(timeout_ms, &|| {
            let _ = handle.drive.step_once(0);
        }),
    };
    #[cfg(not(any(feature = "multi-thread", feature = "config-drive")))]
    let waited = engine.send_wait(timeout_ms, &|| {
        let _ = handle.drive.step_once(0);
    });
    waited.ok_or_else(|| handle.closed_code(Z_ERR_SESSION_CLOSED))
}

/// Wait until everything `session` was handed before this call, by any of its threads and entities, got
/// as far as `options->level` says at every receiver it was meant for, for `options->timeout_ms` of the
/// session's clock at most, and write what it came to to `report` when it is not NULL.
///
/// `Z_OK` once all of it got there and nothing was lost past `options->messages_lost_seen`, nor, for
/// `ZEXT_SEND_WAIT_TAKEN`, not taken past `options->messages_not_taken_seen`;
/// `ZEXT_ERR_SEND_LOST` where something was; `ZEXT_ERR_SEND_NOT_YET` where the time went by first;
/// `ZEXT_ERR_SEND_NOT_TOLD`, nothing waited for, where a receiver does not tell the level asked and
/// `options->where_not_told` says to refuse it; `Z_ERR_NULL` for a null session or options;
/// `Z_EINVAL` for a short struct or a value no constant names; `ZEXT_ERR_UNSUPPORTED` for a
/// reserved byte set or a longer struct with a byte set past this library's;
/// `ZEXT_ERR_NOT_DRIVE_THREAD` for a wait on another thread than the drive thread of a session the
/// application drives; `Z_ERR_SESSION_CLOSED` for a session closed before the call.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `options` is null or holds `struct_size`
/// readable bytes; `report` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_send_wait(
    session: *const z_loaned_session_t,
    options: *const zext_send_wait_options_t,
    report: *mut zext_send_wait_report_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let options = match options_at(options) {
            Ok(options) => options,
            Err(code) => return code,
        };
        let out = if report.is_null() {
            None
        } else {
            match Out::of(report) {
                Ok(out) => Some(out),
                Err(code) => return code,
            }
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        #[cfg(feature = "open-named")]
        if crate::behaviours::withheld(session, crate::behaviours::RECORDS) {
            return crate::result::ZEXT_ERR_BEHAVIOUR_UNNAMED;
        }
        let engine = engine_ref(handle);
        let asks_taken = options.level == ZEXT_SEND_WAIT_TAKEN;
        let not_told = if asks_taken {
            engine.receivers_known().unwrap_or(0)
        } else {
            0
        };
        let refuses = not_told != 0 && options.where_not_told == ZEXT_SEND_WAIT_NOT_TOLD_REFUSE;
        let waited = if refuses {
            Ok(0)
        } else {
            written(handle, options.timeout_ms)
        };
        let waiting = match waited {
            Ok(waiting) => waiting,
            Err(code) => return code,
        };
        let seen = Seen {
            lost: options.messages_lost_seen,
            not_taken: asks_taken.then_some(options.messages_not_taken_seen),
        };
        let found = Found {
            // Inside a call of the session's own transport the counts are behind what the frames
            // below hold: nothing new is told there.
            lost: engine.messages_lost().unwrap_or(seen.lost),
            // No receiver tells this library what its program did not take.
            not_taken: 0,
            waiting,
            not_told,
        };
        if let Some(out) = out {
            out.put(&found.report());
        }
        if refuses {
            ZEXT_ERR_SEND_NOT_TOLD
        } else {
            found.code(seen)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sized::a_short_struct_is_refused_untouched;
    use crate::sized_in::the_size_rule_holds;
    use core::ptr::{null, null_mut};

    /// The options a program that sets the size alone hands the door.
    fn options() -> zext_send_wait_options_t {
        zext_send_wait_options_t {
            struct_size: size_of::<zext_send_wait_options_t>(),
            reserved_size: [0; 8 - size_of::<usize>()],
            level: ZEXT_SEND_WAIT_WRITTEN,
            where_not_told: ZEXT_SEND_WAIT_NOT_TOLD_REFUSE,
            reserved: [0; 2],
            timeout_ms: 0,
            messages_lost_seen: 0,
            messages_not_taken_seen: 0,
        }
    }

    /// What the door answers `options` with no session: `Z_ERR_NULL` for options it takes.
    fn answers(options: &zext_send_wait_options_t) -> ZResult {
        // SAFETY: a null session, a live struct and a null report.
        unsafe { zext_session_send_wait(null(), options, null_mut()) }
    }

    /// The door reads its options by the size rule, and refuses a value no constant names, a
    /// reserved byte set, null options and a short report, each before it looks at the session. The
    /// CONTROL is each value a constant names, taken. Turned red by a door that waits for a level it
    /// does not know, or that takes a byte a later library may give a meaning.
    #[test]
    fn the_door_refuses_what_it_does_not_know() {
        // SAFETY: a null session, the rule's struct and a null report.
        the_size_rule_holds::<zext_send_wait_options_t>(&options(), Z_ERR_NULL, |at| unsafe {
            zext_session_send_wait(null(), at, null_mut())
        });
        for level in [ZEXT_SEND_WAIT_WRITTEN, ZEXT_SEND_WAIT_TAKEN] {
            for where_not_told in [
                ZEXT_SEND_WAIT_NOT_TOLD_REFUSE,
                ZEXT_SEND_WAIT_NOT_TOLD_WRITTEN,
            ] {
                let taken = zext_send_wait_options_t {
                    level,
                    where_not_told,
                    ..options()
                };
                assert_eq!(
                    answers(&taken),
                    Z_ERR_NULL,
                    "CONTROL {level} {where_not_told}"
                );
            }
        }
        let refused = |change: fn(&mut zext_send_wait_options_t)| {
            let mut changed = options();
            change(&mut changed);
            answers(&changed)
        };
        assert_eq!(refused(|options| options.level = 2), Z_EINVAL);
        assert_eq!(refused(|options| options.where_not_told = 2), Z_EINVAL);
        assert_eq!(
            refused(|options| options.reserved = [0, 1]),
            ZEXT_ERR_UNSUPPORTED
        );
        a_short_struct_is_refused_untouched::<zext_send_wait_report_t, _>(
            // SAFETY: a null session, live options and the helper's struct.
            |report| unsafe { zext_session_send_wait(null(), &options(), report) },
            Z_EINVAL,
        );
    }

    /// A loss the program was not told of answers before what waits still, one it was told of is not
    /// told again, and the report holds what was found. Turned red by a loss answered as something
    /// that may arrive yet, or told twice.
    #[test]
    fn a_loss_is_told_once_and_before_what_waits() {
        let found = |lost, waiting| Found {
            lost,
            not_taken: 0,
            waiting,
            not_told: 3,
        };
        let seen = |lost| Seen {
            lost,
            not_taken: None,
        };
        assert_eq!(found(2, 0).code(seen(2)), Z_OK);
        assert_eq!(found(2, 1).code(seen(2)), ZEXT_ERR_SEND_NOT_YET);
        assert_eq!(found(2, 0).code(seen(1)), ZEXT_ERR_SEND_LOST);
        assert_eq!(found(2, 1).code(seen(1)), ZEXT_ERR_SEND_LOST);
        let report = found(2, 1).report();
        assert_eq!(
            (
                report.struct_size,
                report.messages_lost,
                report.messages_not_taken,
                report.receivers_waiting,
                report.receivers_not_told,
            ),
            (size_of::<zext_send_wait_report_t>(), 2, 0, 1, 3)
        );
    }

    /// What a receiver did not take is told as a loss is, to a wait that asks for what was taken and
    /// past what the program was told of, and stands in the report. The CONTROL is a wait that asks for
    /// no more than what was written, which answers by the loss alone. Turned red by a door that reads
    /// `messages_not_taken_seen` for nothing.
    #[test]
    fn what_was_not_taken_is_told_once_to_a_wait_that_asks_it() {
        let found = |waiting| Found {
            lost: 0,
            not_taken: 4,
            waiting,
            not_told: 0,
        };
        let seen = |not_taken| Seen { lost: 0, not_taken };
        assert_eq!(found(0).code(seen(None)), Z_OK, "CONTROL");
        assert_eq!(found(0).code(seen(Some(4))), Z_OK);
        assert_eq!(found(1).code(seen(Some(4))), ZEXT_ERR_SEND_NOT_YET);
        assert_eq!(found(0).code(seen(Some(3))), ZEXT_ERR_SEND_LOST);
        assert_eq!(found(1).code(seen(Some(3))), ZEXT_ERR_SEND_LOST);
        assert_eq!(found(0).report().messages_not_taken, 4);
    }
}

/// The door over two sessions of the simulated world (`crate::sim_world`), one listening and one
/// dialling it.
#[cfg(all(
    test,
    not(wz_additional_apart),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base",
    feature = "config-policy",
    feature = "call-cause"
))]
mod world_tests {
    use super::*;

    use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
    use crate::sim_world::{Fault, Hand, Node, World};
    use crate::{z_bytes_copy_from_str, z_bytes_move, z_put, z_session_loan};
    use core::ptr::null;

    const KEY: &str = "demo/sent";
    /// A wait of a few looks: the world's time stands still, so each passes on the host's.
    const FEW_MS: u32 = 3;

    /// A put of a byte on `node`, with the default options.
    fn put(node: &Node) -> ZResult {
        let key = z_loaned_keyexpr_t::borrowed(KEY.as_ptr(), KEY.len());
        // SAFETY: a session of the world's and values of this frame, the payload moved into the put.
        unsafe {
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
            z_put(
                z_session_loan(node.place()),
                &key,
                z_bytes_move(&mut payload),
                null(),
            )
        }
    }

    /// A wait of `node` as far as `level`, what is lost past `seen` told: its code and its report.
    fn wait(
        node: &Node,
        level: zext_send_wait_level_t,
        where_not_told: zext_send_wait_not_told_t,
        timeout_ms: u32,
        seen: u64,
    ) -> (ZResult, zext_send_wait_report_t) {
        let options = zext_send_wait_options_t {
            struct_size: size_of::<zext_send_wait_options_t>(),
            reserved_size: [0; 8 - size_of::<usize>()],
            level,
            where_not_told,
            reserved: [0; 2],
            timeout_ms,
            messages_lost_seen: seen,
            messages_not_taken_seen: 0,
        };
        let mut report = Found {
            lost: u64::MAX,
            not_taken: 0,
            waiting: usize::MAX,
            not_told: usize::MAX,
        }
        .report();
        // SAFETY: a session of the world's and structs of this frame.
        let code =
            unsafe { zext_session_send_wait(z_session_loan(node.place()), &options, &mut report) };
        (code, report)
    }

    /// [`wait`] until it is written, nothing lost before it told.
    fn written_within(node: &Node, timeout_ms: u32) -> (ZResult, zext_send_wait_report_t) {
        wait(
            node,
            ZEXT_SEND_WAIT_WRITTEN,
            ZEXT_SEND_WAIT_NOT_TOLD_REFUSE,
            timeout_ms,
            0,
        )
    }

    /// A put the peer's stream took is written; one it has no room for is not yet, for a look and
    /// for a wait, and is once the peer reads again; and one whose link ended first is lost, told
    /// once. The CONTROL is the first. Turned red by a wait that answers written for what the link
    /// holds, or by a loss told again.
    #[test]
    fn a_wait_says_what_was_written_what_waits_and_what_was_lost() {
        let world = World::new();
        let listener = world.listening();
        let dialler = world.dialling();
        world.turns_to_rest();
        assert_eq!(put(&dialler), Z_OK);
        let (code, report) = written_within(&dialler, FEW_MS);
        assert_eq!(
            (code, report.messages_lost, report.receivers_waiting),
            (Z_OK, 0, 0),
            "CONTROL"
        );

        world.stop_reading(&listener, 0);
        assert_eq!(put(&dialler), Z_OK);
        for timeout_ms in [0, FEW_MS] {
            let (code, report) = written_within(&dialler, timeout_ms);
            assert_eq!(
                (code, report.messages_lost, report.receivers_waiting),
                (ZEXT_ERR_SEND_NOT_YET, 0, 1),
                "{timeout_ms} ms"
            );
        }
        world.read_again();
        world.turns_to_rest();
        assert_eq!(written_within(&dialler, FEW_MS).0, Z_OK);

        world.stop_reading(&listener, 0);
        assert_eq!(put(&dialler), Z_OK);
        world.fault(&dialler, Fault::Closed);
        let (code, report) = written_within(&dialler, FEW_MS);
        assert_eq!(
            (code, report.messages_lost, report.receivers_waiting),
            (ZEXT_ERR_SEND_LOST, 1, 0)
        );
        let (code, _) = wait(
            &dialler,
            ZEXT_SEND_WAIT_WRITTEN,
            ZEXT_SEND_WAIT_NOT_TOLD_REFUSE,
            FEW_MS,
            report.messages_lost,
        );
        assert_eq!(code, Z_OK, "told once");
        world.end([dialler, listener]);
    }

    /// A wait for what the peer's program took is refused and counts the peer, which does not tell;
    /// where the program asks, the peer is waited for as written and counted still. Turned red by a
    /// `Z_OK` for a level nobody told.
    #[test]
    fn a_level_no_peer_tells_is_refused_or_waited_for_as_written() {
        let world = World::new();
        let listener = world.listening();
        let dialler = world.dialling();
        world.turns_to_rest();
        assert_eq!(put(&dialler), Z_OK);
        let taken =
            |where_not_told| wait(&dialler, ZEXT_SEND_WAIT_TAKEN, where_not_told, FEW_MS, 0);
        let (code, report) = taken(ZEXT_SEND_WAIT_NOT_TOLD_REFUSE);
        assert_eq!(
            (code, report.receivers_waiting, report.receivers_not_told),
            (ZEXT_ERR_SEND_NOT_TOLD, 0, 1)
        );
        let (code, report) = taken(ZEXT_SEND_WAIT_NOT_TOLD_WRITTEN);
        assert_eq!(
            (code, report.receivers_waiting, report.receivers_not_told),
            (Z_OK, 0, 1)
        );
        world.end([dialler, listener]);
    }

    /// A session the application drives is waited for on its drive thread alone, and looked at from
    /// any; a closed one is refused. The CONTROL is the drive thread's wait. Turned red by a wait
    /// that steps such a session on another thread.
    #[test]
    fn a_driven_session_is_waited_for_on_its_drive_thread() {
        let world = World::new();
        let listener = world.listening();
        let mut dialler = world.driven();
        world.turns_to_rest();
        assert_eq!(written_within(&dialler, FEW_MS).0, Z_OK, "CONTROL");
        let other = Hand::nth(1);
        assert_eq!(
            other.run(|| written_within(&dialler, FEW_MS).0),
            ZEXT_ERR_NOT_DRIVE_THREAD
        );
        assert_eq!(other.run(|| written_within(&dialler, 0).0), Z_OK, "a look");
        assert_eq!(world.close(&mut dialler), Z_OK);
        assert_eq!(written_within(&dialler, FEW_MS).0, Z_ERR_SESSION_CLOSED);
        world.end([dialler, listener]);
    }
}
