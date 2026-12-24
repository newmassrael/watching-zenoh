// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one way the program ends when the kernel finds its own invariant broken ([`trap`]): a
//! count given back where no holder was left, which no `Owed` can do, since each is one count
//! taken (docs/design/own-kernel.md 3.3). Reached, some holder's value is gone or about to be, and
//! there is no safe way on. Not a panic: nothing unwinds through the drops of values whose counts
//! are already wrong, nothing is formatted, and no string is linked. One instruction the processor
//! faults on, or on Windows the fast-fail interrupt, which nothing in the process intercepts.

/// The fast-fail code of an application's fatal exit (`FAST_FAIL_FATAL_APP_EXIT`).
#[cfg(all(
    windows,
    any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")
))]
const FAST_FAIL_FATAL_APP_EXIT: u32 = 7;

/// End the program at once. Out of line and cold: no caller's path carries it.
#[cold]
#[inline(never)]
pub fn trap() -> ! {
    fault()
}

#[cfg(all(windows, any(target_arch = "x86", target_arch = "x86_64")))]
#[inline(always)]
fn fault() -> ! {
    // SAFETY: the fast-fail interrupt ends the process; nothing returns.
    unsafe {
        core::arch::asm!(
            "int 0x29",
            in("ecx") FAST_FAIL_FATAL_APP_EXIT,
            options(noreturn, nomem, nostack)
        )
    }
}

#[cfg(all(windows, target_arch = "aarch64"))]
#[inline(always)]
fn fault() -> ! {
    // SAFETY: the fast-fail break ends the process; nothing returns.
    unsafe {
        core::arch::asm!(
            "brk #0xf003",
            in("x0") FAST_FAIL_FATAL_APP_EXIT,
            options(noreturn, nomem, nostack)
        )
    }
}

#[cfg(all(not(windows), any(target_arch = "x86", target_arch = "x86_64")))]
#[inline(always)]
fn fault() -> ! {
    // SAFETY: an undefined instruction the processor faults on; nothing returns.
    unsafe { core::arch::asm!("ud2", options(noreturn, nomem, nostack)) }
}

#[cfg(any(target_arch = "arm", all(not(windows), target_arch = "aarch64")))]
#[inline(always)]
fn fault() -> ! {
    // SAFETY: the permanently undefined instruction the processor faults on; nothing returns.
    unsafe { core::arch::asm!("udf #0", options(noreturn, nomem, nostack)) }
}

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
#[inline(always)]
fn fault() -> ! {
    // SAFETY: the instruction the base set leaves unimplemented, which the processor faults on;
    // nothing returns.
    unsafe { core::arch::asm!("unimp", options(noreturn, nomem, nostack)) }
}

#[cfg(target_arch = "wasm32")]
#[inline(always)]
fn fault() -> ! {
    core::arch::wasm32::unreachable()
}

#[cfg(not(any(
    target_arch = "x86",
    target_arch = "x86_64",
    target_arch = "arm",
    target_arch = "aarch64",
    target_arch = "riscv32",
    target_arch = "riscv64",
    target_arch = "wasm32"
)))]
compile_error!("wz-own names no faulting instruction for this architecture: add one to fatal.rs");

/// A trap seen from outside: the test that traps runs again as a child process of this test
/// binary, and its end is read from there.
#[cfg(all(test, not(loom), any(unix, windows)))]
pub(crate) mod tests {
    /// Set on the child process a test of a trap starts: the child runs what traps.
    const CHILD: &str = "WZ_OWN_TRAP_CHILD";

    /// Whether this process is the child a test of a trap started.
    pub(crate) fn in_child() -> bool {
        std::env::var_os(CHILD).is_some()
    }

    /// Run the test `test` of this binary in a process of its own as the child, and assert that
    /// the process ended by the trap: on a Unix host by the signal of an illegal instruction, on
    /// Windows by the fast-fail status, and neither by a pass nor by a panic's exit.
    pub(crate) fn ends_by_the_trap(test: &str) {
        let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .stdin(std::process::Stdio::null())
            .output()
            .expect("run the trap in a process of its own");
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            // SIGILL: the instruction faulted, so nothing unwound and nothing returned.
            assert_eq!(
                output.status.signal(),
                Some(4),
                "the child of {test} ended otherwise: {:?}",
                output.status
            );
        }
        #[cfg(windows)]
        assert_eq!(
            output.status.code(),
            // STATUS_STACK_BUFFER_OVERRUN, the status of every fast fail.
            Some(0xC000_0409_u32 as i32),
            "the child of {test} ended otherwise: {:?}",
            output.status
        );
    }

    /// The trap ends the process it runs in by a fault, not by a panic and not by returning.
    /// Turned red by a trap that panics (the child exits with the harness's failure code) or
    /// returns (the child passes).
    #[test]
    #[cfg_attr(miri, ignore)]
    fn the_trap_ends_its_process_by_a_fault_not_a_panic() {
        if in_child() {
            super::trap();
        }
        ends_by_the_trap("fatal::tests::the_trap_ends_its_process_by_a_fault_not_a_panic");
    }
}
