//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here is the serial wire this crate's own tests of a
// session's links on the cooperative engine run over; upstream has no file of it, and none of it
// is upstream's.

//! A serial wire of the host for the links' tests: two pseudo-terminals whose masters are pumped
//! into each other, so what a session writes to one slave the session on the other slave reads. A
//! `serial/` endpoint names a device by its path and one pty pair has one path (the slave), hence
//! two pairs. Each slave is held open and never read, and made raw before a session opens it, so a
//! byte pumped early is not echoed or rewritten by the line discipline. Linux only, as the pty calls
//! are.

use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// The panic message of a failed libc call: what was called and the OS's reason.
fn os_error(call: &str) -> String {
    format!("{call}: {}", std::io::Error::last_os_error())
}

/// One pseudo-terminal: the master the pumps read and write, and the slave with its device path,
/// which is what a `serial/` endpoint names.
struct Pty {
    master: File,
    path: String,
    slave: OwnedFd,
}

impl Pty {
    fn open() -> Self {
        // SAFETY: every call's result is checked before it is used, each descriptor is owned from
        // the moment it exists, and `name` outlives the calls that read it.
        unsafe {
            let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            assert!(master >= 0, "{}", os_error("posix_openpt"));
            let master = File::from_raw_fd(master);
            let fd = master.as_raw_fd();
            assert_eq!(libc::grantpt(fd), 0, "{}", os_error("grantpt"));
            assert_eq!(libc::unlockpt(fd), 0, "{}", os_error("unlockpt"));
            let mut name: [libc::c_char; 128] = [0; 128];
            let rc = libc::ptsname_r(fd, name.as_mut_ptr(), name.len());
            assert_eq!(rc, 0, "ptsname_r: errno {rc}");
            let slave = libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY);
            assert!(slave >= 0, "{}", os_error("open(pts)"));
            let slave = OwnedFd::from_raw_fd(slave);
            let mut termios: libc::termios = std::mem::zeroed();
            assert_eq!(
                libc::tcgetattr(slave.as_raw_fd(), &mut termios),
                0,
                "{}",
                os_error("tcgetattr")
            );
            libc::cfmakeraw(&mut termios);
            assert_eq!(
                libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &termios),
                0,
                "{}",
                os_error("tcsetattr")
            );
            let path = CStr::from_ptr(name.as_ptr())
                .to_str()
                .expect("a pts path is UTF-8")
                .to_owned();
            Pty {
                master,
                path,
                slave,
            }
        }
    }
}

/// Two ptys joined master to master. A thread for each way copies what one end writes to the other,
/// and ends once no one holds that end open: the wire, or a session on it.
pub(super) struct Wire {
    _ends: [OwnedFd; 2],
}

impl Wire {
    /// A wire of two fresh ptys; answers it and the device paths of its two ends.
    pub(super) fn new() -> (Self, String, String) {
        let (a, b) = (Pty::open(), Pty::open());
        for (from, to) in [(&a, &b), (&b, &a)] {
            let end = |pty: &Pty| pty.master.try_clone().expect("a hold of the master");
            let (from, to) = (end(from), end(to));
            std::thread::spawn(move || pump(from, to));
        }
        let wire = Wire {
            _ends: [a.slave, b.slave],
        };
        (wire, a.path, b.path)
    }
}

/// Write to `to` what `from` reads until either's slave is held by no one, which its master answers
/// as an error.
fn pump(mut from: File, mut to: File) {
    let mut bytes = [0u8; 4096];
    while let Ok(read @ 1..) = from.read(&mut bytes) {
        if to.write_all(&bytes[..read]).is_err() {
            return;
        }
    }
}
