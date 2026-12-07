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

//! A serial wire of the host for the links' tests: two pseudo-terminals whose masters a thread
//! pumps into each other, so what a session writes to one slave the session on the other slave
//! reads. A `serial/` endpoint names a device by its path and one pty pair has one path (the
//! slave), hence two pairs. Each slave is held open and never read, and made raw before a session
//! opens it, so a byte pumped early is not echoed or rewritten by the line discipline. Linux only,
//! as the pty calls are.

use std::ffi::CStr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// The panic message of a failed libc call: what was called and the OS's reason.
fn os_error(call: &str) -> String {
    format!("{call}: {}", std::io::Error::last_os_error())
}

/// One pseudo-terminal: the master the pump reads and writes, and the slave's device path, which
/// is what a `serial/` endpoint names.
struct Pty {
    master: OwnedFd,
    path: String,
    _slave: OwnedFd,
}

impl Pty {
    fn open() -> Self {
        // SAFETY: every call's result is checked before it is used, each descriptor is owned by an
        // `OwnedFd` from the moment it exists, and `name` outlives the calls that read it.
        unsafe {
            let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            assert!(master >= 0, "{}", os_error("posix_openpt"));
            let master = OwnedFd::from_raw_fd(master);
            let fd = master.as_raw_fd();
            assert_eq!(libc::grantpt(fd), 0, "{}", os_error("grantpt"));
            assert_eq!(libc::unlockpt(fd), 0, "{}", os_error("unlockpt"));
            let flags = libc::fcntl(fd, libc::F_GETFL);
            assert!(flags >= 0, "{}", os_error("fcntl(F_GETFL)"));
            assert_ne!(
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK),
                -1,
                "{}",
                os_error("fcntl(F_SETFL)")
            );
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
                _slave: slave,
            }
        }
    }
}

/// Two ptys joined master to master, pumped by a thread of its own until dropped.
pub(super) struct Wire {
    stop: Arc<AtomicBool>,
    pump: Option<JoinHandle<()>>,
}

impl Wire {
    /// A wire of two fresh ptys; answers it and the device paths of its two ends.
    pub(super) fn new() -> (Self, String, String) {
        let (a, b) = (Pty::open(), Pty::open());
        let (path_a, path_b) = (a.path.clone(), b.path.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let pump = {
            let stop = stop.clone();
            std::thread::spawn(move || pump_bytes(&a, &b, &stop))
        };
        let wire = Wire {
            stop,
            pump: Some(pump),
        };
        (wire, path_a, path_b)
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
    }
}

/// Move bytes both ways between the two masters until `stop`. The masters are non-blocking, so a
/// stop is seen within one poll interval even while a write waits for room.
fn pump_bytes(a: &Pty, b: &Pty, stop: &AtomicBool) {
    let ends = [a.master.as_raw_fd(), b.master.as_raw_fd()];
    let mut buf = [0u8; 4096];
    while !stop.load(Ordering::SeqCst) {
        let mut fds = ends.map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        // SAFETY: `fds` is a live array of two `pollfd`s for the duration of the call.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 20) };
        let mut moved = false;
        if ready > 0 {
            for (from, to) in [(0, 1), (1, 0)] {
                if fds[from].revents & libc::POLLIN == 0 {
                    continue;
                }
                // SAFETY: `buf` is valid for writes of its whole length.
                let n = unsafe { libc::read(ends[from], buf.as_mut_ptr().cast(), buf.len()) };
                if let Ok(n) = usize::try_from(n) {
                    if n > 0 {
                        write_all(ends[to], &buf[..n], stop);
                        moved = true;
                    }
                }
            }
        }
        // A descriptor that reports a condition but yields no bytes would otherwise turn this loop
        // into a spin.
        if ready > 0 && !moved {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn write_all(fd: RawFd, mut bytes: &[u8], stop: &AtomicBool) {
    while !bytes.is_empty() && !stop.load(Ordering::SeqCst) {
        // SAFETY: `bytes` is valid for reads of its whole length.
        let n = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        match usize::try_from(n) {
            Ok(n) if n > 0 => bytes = &bytes[n..],
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}
