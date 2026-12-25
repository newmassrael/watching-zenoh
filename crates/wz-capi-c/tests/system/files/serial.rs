// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `serial/` links of a session, on a pseudo-terminal of the host's.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::thread::JoinHandle;

use wz_capi_c::publisher::Z_CONGESTION_CONTROL_BLOCK;
use wz_capi_c::result::Z_OK;
use wz_host_test_support::stall::until;

use crate::session::{dialled, links_of, listening, open, put, put_under, subscriber};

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

/// A pseudo-terminal: its master, and the path of its slave end.
fn terminal() -> (File, String) {
    // SAFETY: value arguments, each call answering for itself; the master is owned by the `File`
    // from the moment it is known to be one.
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(master >= 0, "a pseudo-terminal");
        let master = File::from_raw_fd(master);
        assert_eq!(libc::grantpt(master.as_raw_fd()), 0);
        assert_eq!(libc::unlockpt(master.as_raw_fd()), 0);
        let slave = slave_name(master.as_raw_fd());
        (master, slave)
    }
}

/// The slave end at `path`, open and raw, so that a byte which lies on it before a session opens
/// it is neither echoed nor rewritten.
fn raw_slave(path: &str) -> File {
    let mut wanted = File::options();
    wanted.read(true).write(true);
    let slave = wanted.custom_flags(libc::O_NOCTTY).open(path).expect(path);
    // SAFETY: `mode` is written by `tcgetattr` before it is read, and the descriptor is the
    // file's, open for the calls.
    unsafe {
        let mut mode: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(slave.as_raw_fd(), &mut mode), 0);
        libc::cfmakeraw(&mut mode);
        assert_eq!(libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &mode), 0);
    }
    slave
}

/// A line between two terminals, for a `serial/` endpoint names a device by its path and one
/// pseudo-terminal has one path to give: what is written at either slave end is read at the
/// other's.
struct Line {
    /// Both slave ends, held open: a master reads its end as gone while no one has it.
    held: Option<[File; 2]>,
    /// A thread for each way, which ends as the slave end it reads from does.
    ways: Vec<JoinHandle<()>>,
}

/// A [`Line`] and the paths of its two ends. The sessions on it end before it is dropped.
fn line() -> (Line, [String; 2]) {
    let ((a, a_path), (b, b_path)) = (terminal(), terminal());
    let held = Some([raw_slave(&a_path), raw_slave(&b_path)]);
    let (a, b) = (Arc::new(a), Arc::new(b));
    let ways = [(a.clone(), b.clone()), (b, a)]
        .into_iter()
        .map(|(from, to)| {
            std::thread::spawn(move || {
                let mut bytes = [0; 4096];
                // A slave end no one has reads as its end on macOS and as an error on Linux.
                while let Ok(n @ 1..) = (&*from).read(&mut bytes) {
                    if (&*to).write_all(&bytes[..n]).is_err() {
                        break;
                    }
                }
            })
        })
        .collect();
    (Line { held, ways }, [a_path, b_path])
}

impl Drop for Line {
    fn drop(&mut self) {
        self.held = None;
        for way in self.ways.drain(..) {
            way.join().expect("a way of the line");
        }
    }
}

/// A client dials the terminal at its end of a line and reaches the peer that listens at the
/// other, and a put of several of the link's frames crosses at its whole length. A line keeps the
/// order of what it carries, so the short put behind the long one says that the long one came or
/// never will. Turned red by links built without the host's serial lines, or by a link that states
/// no bound of its frame, whose put is cut into no parts and is dropped.
#[test]
fn a_client_reaches_a_peer_over_a_serial_line() {
    let (_line, [listened, dialled_at]) = line();
    let peer = listening(&format!("serial/{listened}#baudrate=115200"), &[]);
    let client = dialled(&format!("serial/{dialled_at}#baudrate=115200"), &[]);

    const KEY: &str = "demo/serial";
    const LONG: usize = 5_000;
    let heard = subscriber(&peer, KEY);
    let linked = || {
        let held = links_of(&client).concat();
        assert!(!held.is_empty(), "the session over the line ended");
    };
    until("the client to know of the subscriber", || {
        linked();
        put(&client, KEY, 1);
        !heard.lens().is_empty()
    });
    for len in [LONG, 2] {
        put_under(&client, KEY, len, Z_CONGESTION_CONTROL_BLOCK);
    }
    let came = until("the put behind the long one", || {
        linked();
        let lens = heard.lens();
        lens.contains(&2).then_some(lens)
    });
    assert!(came.contains(&LONG), "the long put is lost: {came:?}");
}

/// A peer listening on the slave end of a pseudo-terminal opens, its `serial/` link holding the
/// line, and one listening on a path that is no terminal is refused, on each POSIX host whose ttys
/// the links open. Turned red by links built without the host's serial lines (the endpoint is a
/// scheme the stack does not carry and the listen fails), or by a line opened on what is no tty.
#[test]
fn a_serial_listener_opens_on_a_tty_and_refuses_what_is_none() {
    let (_master, slave) = terminal();
    drop(listening(&format!("serial/{slave}#baudrate=115200"), &[]));
    let (code, _refused) = open(&[
        ("mode", "\"peer\"".to_owned()),
        (
            "listen/endpoints",
            "[\"serial//dev/null#baudrate=115200\"]".to_owned(),
        ),
    ]);
    assert_ne!(code, Z_OK, "a path that is no terminal opens no line");
}
