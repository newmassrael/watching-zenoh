// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use core::ffi::c_int;

use wz_runtime_coop::session_drive::WaitOn;

mod datagram;
mod links;
mod process;
#[cfg(all(feature = "host-multicast", feature = "scout-group-socket"))]
mod scouting;
mod stream;
mod waits;
#[cfg(feature = "ws")]
mod ws;

/// A bound for a wait whose test says what ends it: an hour, which a wait that missed its event sits
/// out where whoever runs the test sees it.
const LONG_US: u64 = 3_600_000_000;

/// The descriptor a socket names to its owner's wait.
fn fd(on: Option<WaitOn>) -> c_int {
    let Some(WaitOn::Socket(handle)) = on else {
        panic!("a socket names its descriptor, not {on:?}");
    };
    c_int::try_from(handle).expect("a descriptor's number")
}

/// The integer the kernel reports of `fd`'s option `name` at `level`.
fn option(fd: c_int, level: c_int, name: c_int) -> c_int {
    let mut value: c_int = 0;
    let mut len = core::mem::size_of::<c_int>() as libc::socklen_t;
    // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
    let rc =
        unsafe { libc::getsockopt(fd, level, name, (&mut value as *mut c_int).cast(), &mut len) };
    assert_eq!(rc, 0, "the kernel reports the option");
    value
}
