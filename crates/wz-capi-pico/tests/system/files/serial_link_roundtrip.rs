// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `serial/` link through the pico C ABI: a session listening on one tty receives a sample
//! put by a session that dialled another, the two ttys being the two ends of one wire.
//!
//! zenoh-pico builds this link under `Z_FEATURE_LINK_SERIAL` (default 0), and this crate's twin
//! is `transport-link-serial`, off by default: the host's ttys beside its sockets. A build without
//! it fails the open of a `serial/` endpoint (`serial_link_refused`).
//!
//! Both ends open their device BY PATH, which is what the locator names, and one pty pair has
//! only one path (the slave; the master is a descriptor). So the wire is two pty pairs whose
//! masters this process pumps into each other, the shape `wz-integration-tests`' pico serial
//! witness uses. Each slave is held open and never read: a reader on it would take the session's
//! bytes, and a master's read fails with `EIO` once the last descriptor of its slave closes, which
//! is how the wire is taken down.
//! The slaves are made raw before either session opens them, so a byte pumped early is not
//! echoed or rewritten by the line discipline.
//!
//! Linux only: the pty calls are `posix_openpt` and `ptsname_r`, and on macOS a pty opened by
//! path refuses the speed ioctl the serial backend issues (the runtime's serial tests record
//! the same limit).
//!
//! RED reproduction: open the session over its sockets' links alone (drop `coop_host::with_serial`
//! from `session_links` in `src/session.rs`), and the listener's `z_open` fails, its `serial/`
//! locator refused as `Unsupported`.

use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::thread::JoinHandle;

use wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED;
use wz_capi_pico::Z_CONFIG_CONNECT_KEY;

use crate::links::program_time::ProgramTime;
use crate::links::session::{a_sample_crosses, config, value, Opened};

/// The panic message of a failed libc call: what was called and the OS's reason.
fn os_error(call: &str) -> String {
    format!("{call}: {}", std::io::Error::last_os_error())
}

/// One pseudo-terminal: the master the wire reads and writes, and the slave's device path, which is
/// what a `serial/` endpoint names.
struct Pty {
    master: File,
    path: String,
    slave: OwnedFd,
}

impl Pty {
    fn open() -> Self {
        // SAFETY: every call's result is checked before it is used, each descriptor is owned
        // by an `OwnedFd` from the moment it exists, and `name` outlives the calls that read it.
        unsafe {
            let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            assert!(master >= 0, "{}", os_error("posix_openpt"));
            let master = OwnedFd::from_raw_fd(master);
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
                master: File::from(master),
                path,
                slave,
            }
        }
    }
}

/// Two ptys joined master to master: what one end's slave is written, the other end's slave
/// reads. Each way is carried by a thread of its own until this is dropped.
struct Wire {
    slaves: Vec<OwnedFd>,
    ways: Vec<JoinHandle<()>>,
}

impl Wire {
    /// Join `a` and `b`; answers the wire and the two device paths.
    fn join(a: Pty, b: Pty) -> (Self, String, String) {
        let (first, second) = (Arc::new(a.master), Arc::new(b.master));
        let way = |from: &Arc<File>, to: &Arc<File>| {
            let (from, to) = (from.clone(), to.clone());
            std::thread::spawn(move || carry(&from, &to))
        };
        let wire = Self {
            ways: vec![way(&first, &second), way(&second, &first)],
            slaves: vec![a.slave, b.slave],
        };
        (wire, a.path, b.path)
    }
}

/// The sessions have closed their ends, so with the slaves let go of here both ways end.
impl Drop for Wire {
    fn drop(&mut self) {
        self.slaves.clear();
        for way in self.ways.drain(..) {
            // A way that panicked fails its test by the bytes it did not carry.
            let _ = way.join();
        }
    }
}

/// Carry what `from` is written on its slave to the slave of `to`, until either slave is closed.
fn carry(mut from: &File, mut to: &File) {
    let mut bytes = [0u8; 4096];
    while let Ok(read) = from.read(&mut bytes) {
        if to.write_all(&bytes[..read]).is_err() {
            break;
        }
    }
}

#[test]
fn a_sample_crosses_a_serial_link_between_two_pico_sessions() {
    let _program = crate::programs::admit();
    let (_wire, listened, dialled) = Wire::join(Pty::open(), Pty::open());
    a_sample_crosses(
        &format!("serial/{listened}#baudrate=115200"),
        &format!("serial/{dialled}#baudrate=115200"),
    );
}

/// A pin pair names the UART pins of a board, which no tty of a host is: the cooperative engine's
/// host line refuses it when it is dialled, as zenoh-pico's POSIX tty refuses it, and the open
/// fails as pico's does for a link it could not open (`vendor/zenoh-pico/src/link/link.c` @
/// `ret = _Z_ERR_TRANSPORT_OPEN_FAILED;`). Turned red by a host opener that read the pins as a
/// path, or by a dial that took the refusal for a line still to be answered.
#[test]
fn a_pin_pair_names_no_tty_of_the_host() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let pins = value("serial/12.13#baudrate=9600");
    let open = Opened::asked(config(&time, &[(Z_CONFIG_CONNECT_KEY, pins)]));
    assert_eq!(open.err(), Some(Z_ERR_TRANSPORT_OPEN_FAILED));
}
