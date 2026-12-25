// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `serial/` links of a session, on a pseudo-terminal of the host's.

use wz_capi_c::result::Z_OK;

use crate::session::{listening, open};

/// The path of the slave end of the pseudo-terminal whose master is `master`.
///
/// # Safety
/// `master` is the master of a pseudo-terminal that was granted and unlocked.
#[cfg(target_os = "linux")]
unsafe fn slave_name(master: libc::c_int) -> String {
    let mut name = [0 as libc::c_char; 128];
    // SAFETY: a buffer of its length, which `ptsname_r` writes a NUL-terminated path into.
    let path = unsafe {
        assert_eq!(libc::ptsname_r(master, name.as_mut_ptr(), name.len()), 0);
        std::ffi::CStr::from_ptr(name.as_ptr())
    };
    path.to_str().expect("a UTF-8 path").to_owned()
}

/// [`slave_name`] on macOS, whose C library has no `ptsname_r` in the `libc` crate: the path
/// `ptsname` answers in its own buffer, copied before any other call of the thread.
///
/// # Safety
/// `master` is the master of a pseudo-terminal that was granted and unlocked.
#[cfg(target_os = "macos")]
unsafe fn slave_name(master: libc::c_int) -> String {
    // SAFETY: the caller's; `ptsname` answers a NUL-terminated path, read before it is reused.
    let path = unsafe {
        let name = libc::ptsname(master);
        assert!(!name.is_null(), "the slave's path");
        std::ffi::CStr::from_ptr(name)
    };
    path.to_str().expect("a UTF-8 path").to_owned()
}

/// A peer listening on the slave end of a pseudo-terminal opens, its `serial/` link holding the
/// line, and one listening on a path that is no terminal is refused, on each POSIX host whose ttys
/// the links open. Turned red by links built without the host's serial lines (the endpoint is a
/// scheme the stack does not carry and the listen fails), or by a line opened on what is no tty.
#[test]
fn a_serial_listener_opens_on_a_tty_and_refuses_what_is_none() {
    // SAFETY: value arguments, each call answering for itself.
    let (master, slave) = unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(master >= 0, "a pseudo-terminal");
        assert_eq!(libc::grantpt(master), 0);
        assert_eq!(libc::unlockpt(master), 0);
        (master, slave_name(master))
    };
    drop(listening(&format!("serial/{slave}#baudrate=115200"), &[]));
    let (code, _refused) = open(&[
        ("mode", "\"peer\"".to_owned()),
        (
            "listen/endpoints",
            "[\"serial//dev/null#baudrate=115200\"]".to_owned(),
        ),
    ]);
    assert_ne!(code, Z_OK, "a path that is no terminal opens no line");
    // SAFETY: the master this test opened, closed once.
    unsafe { libc::close(master) };
}
