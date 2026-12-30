// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program is answered for each thing a host does with its mutex, condvar or task, one value
//! for one thing on every host.
//!
//! A backend says what came of its call ([`Done`], [`Waited`]) and has no code to say it by, so none
//! of them can answer a failure by a number of its own. zenoh-pico's backends each choose theirs: a
//! mutex already held and a wait the system failed are `_Z_ERR_GENERIC` on Windows
//! (`vendor/zenoh-pico/src/system/windows/system.c` @ `if (!TryAcquireSRWLockExclusive(m)) {`) and
//! `_Z_ERR_SYSTEM_GENERIC` on a POSIX host
//! (`vendor/zenoh-pico/src/system/unix/system.c` @ `_Z_CHECK_SYS_ERR(pthread_mutex_trylock(m));`),
//! a wait with no deadline, a join or a detach that failed is `_Z_RES_OK` on Windows alone, and a thread not given is
//! `_Z_ERR_SYSTEM_TASK_FAILED` there and `_Z_ERR_SYSTEM_GENERIC` on a POSIX host. A program that
//! compares the code runs on one host and not on the other, which is a defect and not followed.

use crate::result::{ZResult, Z_ERR_SYSTEM_GENERIC, Z_ERR_SYSTEM_TASK_FAILED, Z_ETIMEDOUT, Z_OK};

/// The host refused a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refused;

/// What came of a host's call on a mutex, a condvar or a task.
pub(crate) type Done = Result<(), Refused>;

/// What came of a wait with a deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Waited {
    /// It was woken, by a signal or by none.
    Woken,
    /// The deadline came.
    Deadline,
    /// The host refused it.
    Refused,
}

/// What a task whose thread the host did not give is answered, by `z_task_init` and by each door
/// that starts a task of the library's: the read task's (`zp_start_read_task`, an open or a
/// `zext_session_start` that starts it, `zp_start_lease_task` where that starts one) and the
/// stream supervisor's.
pub(crate) const NO_THREAD: ZResult = Z_ERR_SYSTEM_TASK_FAILED;

/// The answer of a call on a mutex or a condvar, and of a task's join and detach. A try of a mutex
/// already held is refused so too.
pub(crate) const fn of_call(done: Done) -> ZResult {
    match done {
        Ok(()) => Z_OK,
        Err(Refused) => Z_ERR_SYSTEM_GENERIC,
    }
}

/// The answer of a wait with a deadline.
pub(crate) const fn of_wait(waited: Waited) -> ZResult {
    match waited {
        Waited::Woken => Z_OK,
        Waited::Deadline => Z_ETIMEDOUT,
        Waited::Refused => Z_ERR_SYSTEM_GENERIC,
    }
}

/// The answer of a task's start.
pub(crate) const fn of_start(done: Done) -> ZResult {
    match done {
        Ok(()) => Z_OK,
        Err(Refused) => NO_THREAD,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table by zenoh-pico's own numbers, on whichever host the test runs: a refused call is
    /// the system's, a deadline its own code, a thread not given the task's. Turned red by a row
    /// that answers another's code.
    #[test]
    fn each_thing_a_host_does_has_one_answer() {
        assert_eq!((of_call(Ok(())), of_call(Err(Refused))), (0, -80));
        assert_eq!((of_start(Ok(())), of_start(Err(Refused))), (0, -79));
        assert_eq!(NO_THREAD, -79);
        assert_eq!(of_wait(Waited::Woken), 0);
        assert_eq!(of_wait(Waited::Deadline), Z_ETIMEDOUT);
        assert_eq!(of_wait(Waited::Refused), -80);
    }
}
