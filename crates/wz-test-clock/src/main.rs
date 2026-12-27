// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-test-clock PROGRAM ARGUMENTS`: runs a program on a clock of its own
//! (docs/deterministic-tests.md, section 13).
//!
//! Every process the program starts is on the same clock. It stands still while any thread of them
//! runs. When all of them wait and nothing is on its way to one, it goes to the earliest deadline
//! they wait for, and that one wait ends. So a wait of an hour takes no time, and a deadline comes
//! no sooner for a host that is slow.
//!
//! The program is any that loads the host's C library, whose calls are answered by a library loaded
//! before it (`c/shim.c`). It ends with the program's own status. Where the clock cannot be the
//! program's (a process that does not load the library, a call that waits by the host's time and
//! that the library does not answer) it says why and ends with 125: nothing was measured.
//!
//! What it leaves to the host: the kernel's own timers of a socket, whose retransmission it waits
//! for, and everything outside the program. A program that waits for what another one, not on this
//! clock, does is told that its time is over at once. A program that reads the time over and over
//! without a wait never sees it move.

#[cfg(target_os = "linux")]
mod keeper;
#[cfg(target_os = "linux")]
mod memory;
#[cfg(target_os = "linux")]
mod stillness;

use std::process::ExitCode;

/// The status of a run that measured nothing.
const NOT_MEASURED: u8 = 125;

#[cfg(target_os = "linux")]
fn run() -> Result<ExitCode, String> {
    use std::os::unix::process::ExitStatusExt;

    let mut arguments = std::env::args_os().skip(1);
    let program = arguments
        .next()
        .ok_or("usage: wz-test-clock PROGRAM [ARGUMENTS]")?;
    let status = keeper::run(program, arguments.collect()).map_err(|keeper::Unkept(why)| why)?;
    let of_signal = || 128 + status.signal().unwrap_or_default();
    let code = status.code().unwrap_or_else(of_signal);
    Ok(ExitCode::from(code as u8))
}

#[cfg(not(target_os = "linux"))]
fn run() -> Result<ExitCode, String> {
    Err("this host is not Linux, whose processes alone it keeps the clock of".to_owned())
}

fn main() -> ExitCode {
    run().unwrap_or_else(|why| {
        eprintln!("wz-test-clock: {why}");
        ExitCode::from(NOT_MEASURED)
    })
}
