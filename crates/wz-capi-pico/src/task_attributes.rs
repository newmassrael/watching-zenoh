// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The attributes of the threads the library starts for a session's tasks (`zext.h`,
//! `zext_session_task_set_attributes`), keyed as the session task doors key a task: the bytes of a
//! thread's stack, the CPUs it may run on and its priority under a scheduling policy, each the
//! host's default where it is not stated.
//!
//! A program that places its threads itself arms a task and runs it on a thread of its own
//! (`session_task`); one that lets the library start them states here what each is started with.
//! The attributes of the read task reach every thread of it, those of a path's task the thread of
//! that task, from the task's next start. A session that states some of its read task reads with
//! threads of its own, not with the receiving threads the sessions of the process share, so what
//! one session states is no other's. What the host does not take is a refusal,
//! never an attribute left unset: the door refuses what can be judged before a thread is made, and
//! the start (`zp_start_read_task`, an open that starts the task) refuses what the host refuses as
//! the thread sets it on itself, the task then not running.
//!
//! In a build with `task-deadlines` the read task's start and stop take deadlines here too: a
//! start waits for each thread it makes to begin until `start_ms` past it, a stop for them to end
//! until `stop_ms`, each answering `Z_ETIMEDOUT` past its own. A path's task starts and stops with
//! the read task, so its deadlines are the read task's, and one stated of it is refused. The
//! members are in the struct of every build, and a build without the capability refuses a deadline
//! stated as one it has no form of.
//!
//! A task's threads are given the name stated (`name`), copied into the attributes, so the
//! program's text need not outlive the call. zenoh-pico's task attributes carry a name on its
//! FreeRTOS platforms alone, a borrowed `const char *` the kernel copies at most
//! `configMAX_TASK_NAME_LEN` (16) bytes of as it makes the task
//! (`vendor/zenoh-pico/include/zenoh-pico/system/platform/freertos/lwip.h` @
//! `const char *name;`, `vendor/zenoh-pico/src/system/freertos/system.c` @
//! `xTaskCreate(z_task_wrapper, attr->name`, `vendor/freertos-kernel/tasks.c` @
//! `pxNewTCB->pcTaskName[ x ] = pcName[ x ];`); on Unix and Windows its attributes are the host's
//! own, which name no thread. The name is shown where the host names a thread (Linux, Android,
//! Apple's hosts, Windows) and left out elsewhere, never refused.

use core::ffi::c_char;
#[cfg(feature = "task-deadlines")]
use wz_capi_coop::ReadTaskTiming;

use wz_capi_coop::{
    AttributeRefused, SchedulingPolicy, TaskAttributesRefused, ThreadAttributes, ThreadName,
    ThreadPriority, THREAD_NAME_BYTES,
};

#[cfg(feature = "task-deadlines")]
use crate::result::Z_ETIMEDOUT;
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::session::{session_handle, z_loaned_session_t};
use crate::session_task::{task_of, Task};

/// A scheduling policy of `zext_task_attributes_t`.
pub type zext_task_policy_t = u8;
/// The host's time-sharing scheduler, the level on its own scale: the thread's nice value on Linux
/// and Android (-20 the highest, 19 the lowest), a level `SetThreadPriority` takes on Windows (-15,
/// -2 to 2, 15).
pub const ZEXT_TASK_POLICY_SYSTEM: zext_task_policy_t = 0;
/// First in, first out at a fixed level (POSIX's `SCHED_FIFO`).
pub const ZEXT_TASK_POLICY_FIFO: zext_task_policy_t = 1;
/// Round robin at a fixed level (POSIX's `SCHED_RR`).
pub const ZEXT_TASK_POLICY_ROUND_ROBIN: zext_task_policy_t = 2;
/// The bytes of `zext_task_attributes_t`'s `name`, its NUL among them.
pub const ZEXT_TASK_NAME_BYTES: usize = 16;
const _: () = assert!(ZEXT_TASK_NAME_BYTES == THREAD_NAME_BYTES);

/// What a program states of the thread a task of a session is started on, sized by the program
/// (`crate::sized_in`). Zero is the host's default for each member.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_task_attributes_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The bytes of the thread's stack, 0 for the host's default.
    pub stack_bytes: u64,
    /// The CPUs the thread may run on, bit `n` CPU `n`, 0 for those its maker may run on.
    pub affinity: u64,
    /// The thread's level under `policy`, read where `priority_stated` is 1.
    pub priority: i32,
    /// The policy `priority` is of (`ZEXT_TASK_POLICY_*`).
    pub policy: zext_task_policy_t,
    /// 1: the thread runs at `priority` under `policy`; 0: at its maker's.
    pub priority_stated: u8,
    /// Zero.
    pub reserved: [u8; 2],
    /// The milliseconds a start of the read task waits for each thread it makes to begin, 0 for
    /// no deadline; the read task's alone, and a build with `task-deadlines`'s.
    pub start_ms: u32,
    /// The milliseconds a stop of the read task waits for its threads to end, 0 for no deadline;
    /// the read task's alone, and a build with `task-deadlines`'s.
    pub stop_ms: u32,
    /// The name each thread of the task is given, NUL-ended: at most 15 bytes of printable ASCII,
    /// empty for the name the library gives it.
    pub name: [c_char; ZEXT_TASK_NAME_BYTES],
}

// SAFETY: `#[repr(C)]`, its first field `struct_size`, and all-zero bytes the host's default for
// every member. A program built before `name` sizes the struct to it, and states no name.
unsafe impl crate::sized_in::SizedIn for zext_task_attributes_t {
    const BASE: usize = core::mem::offset_of!(Self, name);
}

/// The name `raw` holds, or `Z_EINVAL` for one with no NUL in its room or holding a byte that is
/// not printable ASCII.
fn name_of(raw: &[c_char; ZEXT_TASK_NAME_BYTES]) -> Result<ThreadName, ZResult> {
    let bytes = raw.map(|unit| u8::from_ne_bytes(unit.to_ne_bytes()));
    let name = bytes
        .iter()
        .position(|&byte| byte == 0)
        .and_then(|end| bytes.get(..end))
        .ok_or(Z_EINVAL)?;
    ThreadName::new(name).map_err(|_| Z_EINVAL)
}

/// The attributes `raw` states, or the code a malformed struct is refused with: `Z_EINVAL` for a
/// policy the header names not or a priority stated otherwise than by 0 or 1, a policy or a level
/// given with no priority stated, a stack past the target's addresses, or a malformed name;
/// `ZEXT_ERR_UNSUPPORTED` for reserved bytes set.
fn attributes_of(raw: &zext_task_attributes_t) -> Result<ThreadAttributes, ZResult> {
    if raw.reserved != [0; 2] || raw.reserved_size.iter().any(|&byte| byte != 0) {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let stack_bytes = usize::try_from(raw.stack_bytes).map_err(|_| Z_EINVAL)?;
    let policy = match raw.policy {
        ZEXT_TASK_POLICY_SYSTEM => SchedulingPolicy::System,
        ZEXT_TASK_POLICY_FIFO => SchedulingPolicy::Fifo,
        ZEXT_TASK_POLICY_ROUND_ROBIN => SchedulingPolicy::RoundRobin,
        _ => return Err(Z_EINVAL),
    };
    let priority = match raw.priority_stated {
        0 if raw.policy == ZEXT_TASK_POLICY_SYSTEM && raw.priority == 0 => None,
        1 => Some(ThreadPriority {
            policy,
            level: raw.priority,
        }),
        _ => return Err(Z_EINVAL),
    };
    Ok(ThreadAttributes {
        stack_bytes,
        affinity: raw.affinity,
        priority,
        name: name_of(&raw.name)?,
    })
}

/// The deadlines `raw` states of the read task's start and stop, or `Z_EINVAL` for one stated of
/// a task past it, which starts and stops with the read task.
#[cfg(feature = "task-deadlines")]
fn timing_of(task: &Task, raw: &zext_task_attributes_t) -> Result<ReadTaskTiming, ZResult> {
    let timing = ReadTaskTiming {
        start_ms: raw.start_ms,
        stop_ms: raw.stop_ms,
    };
    match task {
        Task::Read => Ok(timing),
        #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
        Task::Path(_) if timing != ReadTaskTiming::default() => Err(Z_EINVAL),
        #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
        Task::Path(_) => Ok(timing),
    }
}

/// `ZEXT_ERR_UNSUPPORTED` for a deadline `raw` states of a task's start or stop: a build without
/// `task-deadlines` has no form of one.
#[cfg(not(feature = "task-deadlines"))]
fn no_deadline_stated(raw: &zext_task_attributes_t) -> Result<(), ZResult> {
    if raw.start_ms != 0 || raw.stop_ms != 0 {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    Ok(())
}

/// The code an attribute the host does not take is refused with: `ZEXT_ERR_UNSUPPORTED` for one
/// it has no form of, `Z_EINVAL` for a value it does not take, zenoh-pico's code of a task not
/// started for one refused to the process, the one code of a host that gives no thread
/// (`crate::os::answers`), zenoh-pico's out of memory for a heap with no room for the thread's
/// record, and, with `task-deadlines`, `Z_ETIMEDOUT` for a thread that did not begin by the
/// start's deadline.
pub(crate) fn refusal_code(refused: AttributeRefused) -> ZResult {
    match refused {
        AttributeRefused::Unsupported => ZEXT_ERR_UNSUPPORTED,
        AttributeRefused::OutOfRange => Z_EINVAL,
        AttributeRefused::NotPermitted => crate::result::Z_ERR_FAILED_TO_SPAWN_TASK,
        AttributeRefused::NoThread => crate::os::answers::NO_THREAD,
        AttributeRefused::NoRoom => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
        #[cfg(feature = "task-deadlines")]
        AttributeRefused::TimedOut => Z_ETIMEDOUT,
    }
}

/// State what `session`'s task `index` is started on from its next start: `attributes`, read no
/// further than its `struct_size`. `Z_OK`; `Z_ERR_NULL` for a NULL session or attributes;
/// `Z_EINVAL` for an index past the count, a malformed struct, a value the host does not take, or
/// a deadline stated of a path's task; `ZEXT_ERR_UNSUPPORTED` for an attribute the host has no
/// form of, a deadline in a build without `task-deadlines` or on a platform that keeps none, or on
/// the tokio engine. A refused call changes nothing.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `attributes` is null or points at a
/// `zext_task_attributes_t` whose `struct_size` bytes are readable.
#[no_mangle]
pub unsafe extern "C" fn zext_session_task_set_attributes(
    session: *const z_loaned_session_t,
    index: usize,
    attributes: *const zext_task_attributes_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the caller's: null, or a struct of `struct_size` readable bytes.
        let (attributes, raw) = match unsafe { crate::sized_in::read_in(attributes) }
            .and_then(|raw| Ok((attributes_of(&raw)?, raw)))
        {
            Ok(read) => read,
            Err(code) => return code,
        };
        let task = match task_of(handle, index) {
            Ok(task) => task,
            Err(code) => return code,
        };
        #[cfg(not(feature = "task-deadlines"))]
        if let Err(code) = no_deadline_stated(&raw) {
            return code;
        }
        #[cfg(feature = "task-deadlines")]
        let timing = match timing_of(&task, &raw) {
            Ok(timing) => timing,
            Err(code) => return code,
        };
        let kept = match task {
            #[cfg(not(feature = "task-deadlines"))]
            Task::Read => handle.drive.set_read_task_attributes(attributes),
            #[cfg(feature = "task-deadlines")]
            Task::Read => match timing.check() {
                Ok(()) => handle
                    .drive
                    .set_read_task_attributes(attributes)
                    .and_then(|()| handle.drive.set_read_task_timing(timing)),
                Err(refused) => Err(TaskAttributesRefused::Refused(refused)),
            },
            #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
            Task::Path(path) => handle.drive.set_path_task_attributes(path, attributes),
        };
        match kept {
            Ok(()) => Z_OK,
            Err(TaskAttributesRefused::NoTask) => Z_EINVAL,
            Err(TaskAttributesRefused::Refused(refused)) => refusal_code(refused),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The struct of this build, every member at its host default.
    const HOST: zext_task_attributes_t = zext_task_attributes_t {
        struct_size: core::mem::size_of::<zext_task_attributes_t>(),
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        stack_bytes: 0,
        affinity: 0,
        priority: 0,
        policy: ZEXT_TASK_POLICY_SYSTEM,
        priority_stated: 0,
        reserved: [0; 2],
        start_ms: 0,
        stop_ms: 0,
        name: [0; ZEXT_TASK_NAME_BYTES],
    };

    /// `text` in the room of `name`, the rest of it NUL.
    fn name_room(text: &[u8]) -> [c_char; ZEXT_TASK_NAME_BYTES] {
        let mut room = [0; ZEXT_TASK_NAME_BYTES];
        for (cell, &byte) in room.iter_mut().zip(text) {
            *cell = c_char::from_ne_bytes([byte]);
        }
        room
    }

    /// The struct is laid as the header declares it. Turned red by a member moved or resized.
    #[test]
    fn the_struct_is_laid_as_the_header_declares_it() {
        use core::mem::{offset_of, size_of};
        assert_eq!(offset_of!(zext_task_attributes_t, stack_bytes), 8);
        assert_eq!(offset_of!(zext_task_attributes_t, affinity), 16);
        assert_eq!(offset_of!(zext_task_attributes_t, priority), 24);
        assert_eq!(offset_of!(zext_task_attributes_t, policy), 28);
        assert_eq!(offset_of!(zext_task_attributes_t, priority_stated), 29);
        assert_eq!(offset_of!(zext_task_attributes_t, start_ms), 32);
        assert_eq!(offset_of!(zext_task_attributes_t, stop_ms), 36);
        assert_eq!(offset_of!(zext_task_attributes_t, name), 40);
        assert_eq!(size_of::<zext_task_attributes_t>(), 56);
    }

    /// A program built before the name sizes the struct to it and is read with no name; the base
    /// is that size, so it is not refused as short. Turned red by a base moved past `stop_ms`.
    #[test]
    fn a_struct_without_the_name_is_read_with_none() {
        use crate::sized_in::SizedIn;
        assert_eq!(zext_task_attributes_t::BASE, 40);
        let stated = zext_task_attributes_t {
            affinity: 0b1,
            name: name_room(b"wz-read"),
            ..HOST
        };
        crate::sized_in::the_size_rule_holds(&stated, Z_OK, |at| {
            // SAFETY: the rule hands a struct of its `struct_size` readable bytes.
            match unsafe { crate::sized_in::read_in(at) } {
                Ok(read) => {
                    let name = attributes_of(&read).map(|read| read.name);
                    let whole = read.struct_size >= core::mem::size_of::<zext_task_attributes_t>();
                    let expected = if whole {
                        ThreadName::new(b"wz-read").expect("printable and short")
                    } else {
                        ThreadName::NONE
                    };
                    assert_eq!(name, Ok(expected), "a struct of {} bytes", read.struct_size);
                    Z_OK
                }
                Err(code) => code,
            }
        });
    }

    /// The name is copied as stated up to its NUL, empty none, and one with no NUL in its room or
    /// holding a byte that is not printable ASCII is refused. Turned red by a name read past its
    /// NUL, cut instead of refused, or let in with a control byte (`name_of`).
    #[test]
    fn the_name_is_copied_to_its_nul_or_refused() {
        let read = |name| attributes_of(&zext_task_attributes_t { name, ..HOST });
        assert_eq!(
            read(name_room(b"wz-read-task")).map(|read| read.name),
            Ok(ThreadName::new(b"wz-read-task").expect("printable and short"))
        );
        let mut past_nul = name_room(b"wz");
        past_nul[5] = c_char::from_ne_bytes(*b"x");
        assert_eq!(
            read(past_nul).map(|read| read.name.as_bytes().to_vec()),
            Ok(b"wz".to_vec()),
            "nothing past the NUL is read"
        );
        assert_eq!(
            read(name_room(b"")).map(|read| read.is_host()),
            Ok(true),
            "an empty name is none"
        );
        let mut whole_room = name_room(b"wz-sixteen-bytes");
        assert_eq!(read(whole_room), Err(Z_EINVAL), "no NUL in the room");
        whole_room[15] = 0;
        assert!(read(whole_room).is_ok(), "CONTROL: 15 bytes and the NUL");
        assert_eq!(
            read(name_room(b"wz\tread")),
            Err(Z_EINVAL),
            "a control byte"
        );
        assert_eq!(
            read(name_room(b"wz-\xff")),
            Err(Z_EINVAL),
            "a byte past ASCII"
        );
    }

    /// Each member is read as stated, zero the host's default. Turned red by a member read as
    /// another, a priority read where it is not stated, or a policy mapped to another.
    #[test]
    fn the_members_are_read_as_stated() {
        assert_eq!(attributes_of(&HOST), Ok(ThreadAttributes::HOST));
        let stated = zext_task_attributes_t {
            stack_bytes: 1 << 20,
            affinity: 0b10,
            priority: 7,
            policy: ZEXT_TASK_POLICY_ROUND_ROBIN,
            priority_stated: 1,
            ..HOST
        };
        assert_eq!(
            attributes_of(&stated),
            Ok(ThreadAttributes {
                stack_bytes: 1 << 20,
                affinity: 0b10,
                priority: Some(ThreadPriority {
                    policy: SchedulingPolicy::RoundRobin,
                    level: 7,
                }),
                name: ThreadName::NONE,
            })
        );
        for (policy, expected) in [
            (ZEXT_TASK_POLICY_SYSTEM, SchedulingPolicy::System),
            (ZEXT_TASK_POLICY_FIFO, SchedulingPolicy::Fifo),
        ] {
            let raw = zext_task_attributes_t {
                policy,
                priority_stated: 1,
                ..HOST
            };
            assert_eq!(
                attributes_of(&raw).map(|read| read.priority.map(|priority| priority.policy)),
                Ok(Some(expected))
            );
        }
    }

    /// A malformed struct is refused by its code. Turned red by a member let through that the
    /// header does not name, or reserved bytes ignored.
    #[test]
    fn a_malformed_struct_is_refused_by_its_code() {
        for (raw, code, why) in [
            (
                zext_task_attributes_t {
                    policy: 3,
                    priority_stated: 1,
                    ..HOST
                },
                Z_EINVAL,
                "a policy the header does not name",
            ),
            (
                zext_task_attributes_t {
                    priority_stated: 2,
                    ..HOST
                },
                Z_EINVAL,
                "a priority stated by 2",
            ),
            (
                zext_task_attributes_t {
                    policy: ZEXT_TASK_POLICY_FIFO,
                    ..HOST
                },
                Z_EINVAL,
                "a policy with no priority",
            ),
            (
                zext_task_attributes_t {
                    priority: 5,
                    ..HOST
                },
                Z_EINVAL,
                "a level with no priority",
            ),
            (
                zext_task_attributes_t {
                    reserved: [0, 1],
                    ..HOST
                },
                ZEXT_ERR_UNSUPPORTED,
                "reserved bytes set",
            ),
        ] {
            assert_eq!(attributes_of(&raw), Err(code), "{why}");
        }
    }

    /// Each refusal of the host answers its code. Turned red by a refusal answered as another.
    #[test]
    fn each_refusal_answers_its_code() {
        assert_eq!(
            refusal_code(AttributeRefused::Unsupported),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(refusal_code(AttributeRefused::OutOfRange), Z_EINVAL);
        assert_eq!(refusal_code(AttributeRefused::NotPermitted), -121);
        assert_eq!(refusal_code(AttributeRefused::NoThread), -79);
        assert_eq!(refusal_code(AttributeRefused::NoRoom), -78);
        #[cfg(feature = "task-deadlines")]
        assert_eq!(refusal_code(AttributeRefused::TimedOut), Z_ETIMEDOUT);
    }

    /// The deadlines are read as stated of the read task, zero none, and refused of a path's
    /// task, which starts and stops with it. Turned red by one read as the other, or a path's
    /// task given a deadline the read task's stop never reads.
    #[cfg(feature = "task-deadlines")]
    #[test]
    fn the_deadlines_are_read_as_stated_of_the_read_task_alone() {
        assert_eq!(timing_of(&Task::Read, &HOST), Ok(ReadTaskTiming::default()));
        let stated = zext_task_attributes_t {
            start_ms: 20,
            stop_ms: 50,
            ..HOST
        };
        assert_eq!(
            timing_of(&Task::Read, &stated),
            Ok(ReadTaskTiming {
                start_ms: 20,
                stop_ms: 50,
            })
        );
        #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
        {
            assert_eq!(timing_of(&Task::Path(0), &stated), Err(Z_EINVAL));
            assert_eq!(
                timing_of(&Task::Path(0), &HOST),
                Ok(ReadTaskTiming::default()),
                "CONTROL: a path's task with no deadline is kept"
            );
        }
    }

    /// A build without `task-deadlines` refuses a deadline stated of a start or a stop as one it has
    /// no form of, and takes the struct with none. Turned red by a deadline let through that no
    /// start or stop of the build reads.
    #[cfg(not(feature = "task-deadlines"))]
    #[test]
    fn a_deadline_is_refused_by_a_build_that_keeps_none() {
        assert_eq!(
            no_deadline_stated(&HOST),
            Ok(()),
            "CONTROL: no deadline stated"
        );
        for raw in [
            zext_task_attributes_t {
                start_ms: 20,
                ..HOST
            },
            zext_task_attributes_t {
                stop_ms: 50,
                ..HOST
            },
        ] {
            assert_eq!(no_deadline_stated(&raw), Err(ZEXT_ERR_UNSUPPORTED));
        }
    }

    /// Each allocation a start of the read task asks for, refused alone, is answered as a full heap
    /// is, with no task left running, and the same session's start that has room then runs one; with
    /// no deadline and with one stated, whose start tells the caller that its thread began. The
    /// CONTROL is the start whose every allocation is given, the last of each. Turned red by an
    /// allocation that ends the program when it is refused, one answered by another code, or a
    /// refused start that leaves its task's place taken.
    #[cfg(all(
        feature = "task-deadlines",
        feature = "multi-thread",
        feature = "peer",
        feature = "link-tcp"
    ))]
    #[test]
    fn a_start_of_the_read_task_answers_each_allocation_it_is_refused() {
        use crate::session::{
            listening_unread_on_loopback, z_session_drop, z_session_loan, z_session_loan_mut,
            z_session_move, zp_read_task_is_running, zp_start_read_task, zp_stop_read_task,
        };
        for start_ms in [0, 600_000] {
            let mut session = listening_unread_on_loopback();
            // SAFETY: the session is live and this frame's, its doors called from this thread, and
            // it is dropped once.
            unsafe {
                let stated = zext_task_attributes_t { start_ms, ..HOST };
                assert_eq!(
                    zext_session_task_set_attributes(z_session_loan(&session), 0, &stated),
                    Z_OK
                );
                let mut start =
                    || zp_start_read_task(z_session_loan_mut(&mut session), core::ptr::null());
                let mut refusals = 0;
                loop {
                    let (code, reached) = crate::test_heap::refused_at(refusals, &mut start);
                    if !reached {
                        assert_eq!(code, Z_OK, "CONTROL: every allocation was given");
                        break;
                    }
                    assert_eq!(
                        code, -78,
                        "deadline {start_ms}: allocation {refusals} refused"
                    );
                    refusals += 1;
                }
                assert!(refusals > 0, "the thread's record is the heap's");
                assert!(zp_read_task_is_running(z_session_loan(&session)));
                assert_eq!(zp_stop_read_task(z_session_loan_mut(&mut session)), Z_OK);
                z_session_drop(z_session_move(&mut session));
            }
        }
    }

    /// The door refuses a NULL session and NULL attributes before anything is kept, and keeps
    /// the size rule of a sized struct. Turned red by a door that reads past a NULL, or past the
    /// program's `struct_size`.
    #[test]
    fn a_null_argument_is_refused_and_the_size_rule_holds() {
        // SAFETY: null is the case the door handles itself; the struct is this frame's.
        unsafe {
            assert_eq!(
                zext_session_task_set_attributes(core::ptr::null(), 0, &HOST),
                Z_ERR_NULL
            );
        }
        crate::sized_in::the_size_rule_holds(&HOST, Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }
                .and_then(|raw| attributes_of(&raw))
                .map_or_else(|code| code, |_| Z_OK)
        });
    }
}
