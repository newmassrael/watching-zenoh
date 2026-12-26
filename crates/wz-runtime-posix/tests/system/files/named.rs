// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A socket by the wait it names, which a build whose links have an owner's waits gives, and what
//! the system says of it by that name.

use core::ffi::c_int;

#[cfg(unix)]
pub use libc as sys;
#[cfg(windows)]
pub use windows_sys::Win32::Networking::WinSock as sys;
use wz_runtime_coop::session_drive::{LinkWaits, WaitOn};
use wz_runtime_posix::host;

/// The codes the system refuses with, each by one name on every host.
pub mod codes {
    #[cfg(unix)]
    pub use libc::{
        EADDRINUSE as IN_USE, EAFNOSUPPORT as NO_FAMILY, ECONNREFUSED as REFUSED,
        EMFILE as NO_MORE_SOCKETS,
    };
    #[cfg(windows)]
    pub use windows_sys::Win32::Networking::WinSock::{
        WSAEADDRINUSE as IN_USE, WSAEAFNOSUPPORT as NO_FAMILY, WSAECONNREFUSED as REFUSED,
        WSAEMFILE as NO_MORE_SOCKETS,
    };
}

/// A bound for a wait whose test says what ends it: an hour, which a wait that missed its event sits
/// out where whoever runs the test sees it.
pub const LONG_US: u64 = 3_600_000_000;

/// The number the system knows a socket by.
#[cfg(unix)]
pub type Socket = c_int;
#[cfg(windows)]
pub type Socket = sys::SOCKET;

/// The number of the socket that names `on` to its owner's wait.
pub fn raw(on: Option<WaitOn>) -> Socket {
    let Some(WaitOn::Socket(handle)) = on else {
        panic!("a socket names itself, not {on:?}");
    };
    #[cfg(unix)]
    let handle = c_int::try_from(handle).expect("a descriptor's number");
    handle
}

/// The integer the system reports of `socket`'s option `name` at `level`.
pub fn option(socket: Socket, level: c_int, name: c_int) -> c_int {
    let mut value: c_int = 0;
    let mut len = core::mem::size_of::<c_int>() as _;
    // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
    let rc = unsafe {
        sys::getsockopt(
            socket,
            level,
            name,
            (&mut value as *mut c_int).cast(),
            &mut len,
        )
    };
    assert_eq!(rc, 0, "the system reports the option");
    value
}

/// A session's waits, which keep room for `links` sockets as an open keeps it.
pub fn waits(links: usize) -> host::Waits {
    let waits: host::Waits = Default::default();
    waits.hold_links(links).expect("the host has room");
    waits
}
