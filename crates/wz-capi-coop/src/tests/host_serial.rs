// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a serial wire: one listens on a tty and one dials another, the host's links
//! composed with `serial/` links as `host_serial` composes them for every ABI (placed in
//! `SerialPlace`, wrapped by `with_serial`), and a put of the dialler reaches the listener's
//! subscriber. Each session is driven as a program of its build drives it (`Driven`).
//!
//! A `serial/` endpoint names a device by its path, and one pty pair has one path (the slave), so
//! the wire is two pty pairs whose masters a thread of the test pumps into each other. Each slave
//! is held open and never read, and made raw before either session opens it, so a byte pumped
//! early is not echoed or rewritten by the line discipline. Linux only, as the pty calls are.

use std::ffi::CStr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use wz_capi_port::{SubscriberSink, WireKey};
use wz_host_test_support::stall::until;
use wz_runtime_posix::host;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::driven::Driven;
use super::{client_config, config_zid, host_links, HostLinks, LOOPBACK};
use crate::host_serial::{with_serial, SerialPlace, WithSerial};
use crate::{ComposedLinks, CoopConfig, EngineHold, OpenError, Session};

/// The place of the host's sockets with a serial line beside them.
type Place = SerialPlace<<HostLinks as ComposedLinks>::Place>;

/// The host's links placed in [`Place`], with `serial/` links beside them.
type Links = WithSerial<<HostLinks as ComposedLinks>::PlacedIn<Place>>;

type Engine = Session<Links, host::Clock>;

/// The open of a session over the host's links and its ttys, under `config`.
fn open_on(config: crate::tests::Stated) -> Result<EngineHold<Engine>, OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    let links = host_links(LOOPBACK, host::TcpDial::DEFAULT)
        .waited_by_owner()
        .placed_in::<Place>();
    Engine::open_stated_under(
        with_serial(links).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
}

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

/// Two ptys joined master to master: what one end's slave is written, the other end's slave reads.
/// Pumped by a thread of its own until dropped.
struct Wire {
    stop: Arc<AtomicBool>,
    pump: Option<JoinHandle<()>>,
}

impl Wire {
    /// Join `a` and `b`; answers the wire and the two device paths.
    fn join(a: Pty, b: Pty) -> (Self, String, String) {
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

/// A session that dials the listener's tty over the wire reaches it, and a put it makes, several
/// serial frames long, arrives whole at the listener's subscriber, which the put behind it on the
/// same line, whose order the line keeps, says it did. Turned red by links that are
/// not placed beside a line (the serial links' `SessionLinks` does not hold, and this does not
/// compile), by a stack without the serial links (the `serial/` listener is refused and the
/// listener's open fails), by a link that loses or alters what it carries, or by one that tells
/// its session no bound of its frame, whose put is cut into no parts and is dropped.
#[test]
fn a_put_crosses_a_serial_wire_between_two_sessions() {
    const KEY: &str = "demo/serial/x";
    let payload: Arc<[u8]> = (0..=250u8).cycle().take(3_200).collect();
    assert!(payload.len() > 2 * wz_session_core::serial_link::SERIAL_MTU);
    let (_wire, listened, dialled) = Wire::join(Pty::open(), Pty::open());
    let listener = Driven::open(move || {
        open_on(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("serial/{listened}#baudrate=115200")]),
        )
        .expect("the listener opens on its tty")
    });
    let heard: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let into = heard.clone();
    listener.call(move |engine| {
        engine
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the listener declares the subscriber");
    });
    let dialler = Driven::open(move || {
        open_on(
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![format!("serial/{dialled}#baudrate=115200")]),
        )
        .expect("the dialler reaches the listener over the wire")
    });
    let put = |payload: Arc<[u8]>, congestion| {
        dialler.call(move |engine| {
            let remote = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion);
            engine
                .publish_on_wire_all(KEY, &WireKey::literal(), &payload, &remote)
                .expect("a put the link carries");
        });
    };
    let last = || heard.lock().unwrap().last().cloned();
    until("the dialler to know of the subscriber", || {
        put(Arc::from(*b"known"), CongestionControl::Drop);
        last()
    });
    put(payload.clone(), CongestionControl::Block);
    put(Arc::from(*b"behind"), CongestionControl::Block);
    until("the put behind the long one", || {
        last().is_some_and(|came| came == b"behind")
    });
    assert!(
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|came| came[..] == payload[..]),
        "the long put arrived whole before the one behind it"
    );
}

/// A pin pair names the UART pins of a board, which no tty of a host is: the host's line refuses
/// it, and a session that must dial it does not open. Turned red by a host opener that reads the
/// pins as a path, or a dial that takes the refusal for a line still to be answered.
#[test]
fn a_pin_pair_names_no_tty_of_the_host() {
    let refused = open_on(
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc2),
                ..asks
            })
            .dial(vec!["serial/12.13#baudrate=9600".to_owned()]),
    );
    assert!(refused.is_err(), "a session opened over a pin pair");
}

/// A `serial/` listener's read waits for input past a look between the puts of the dialler: while
/// the link holds the line its port gives no wait, and sleeps until the line comes back, so it
/// owes the session no look at each step. Turned red by a serial port asked at every step while
/// a link holds its line (`SerialListener::asked_when_ready` false then), or by a port that gives
/// no wait and is not let sleep on the session's wake (`Listening::asleep`), either of which
/// bounds every read's wait at a look.
#[cfg(feature = "threads")]
#[test]
fn a_serial_listener_s_read_waits_past_a_look_between_puts() {
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    /// How long a wait for an event of the sessions may take before the test calls the run
    /// stalled: a guard against a hang, never a verdict.
    const STALL: Duration = Duration::from_secs(20);
    const KEY: &str = "demo/serial/kept";
    let (_wire, listened, dialled) = Wire::join(Pty::open(), Pty::open());
    let listener = Driven::open(move || {
        open_on(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    idle_wait_ms: 2_000,
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("serial/{listened}#baudrate=115200")]),
        )
        .expect("the listener opens on its tty")
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let dialler = Driven::open(move || {
        open_on(
            client_config()
                .with(|config| CoopConfig {
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![format!("serial/{dialled}#baudrate=115200")]),
        )
        .expect("the dialler reaches the listener over the wire")
    });
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    while heard.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < stalled,
            "STALL: no put reached the listener"
        );
        dialler
            .publish_on_wire_all(KEY, &WireKey::literal(), b"first", &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
    let kept_before = listener.takes.waits_past_look.load(Ordering::SeqCst);
    for _ in 0..20 {
        let before = heard.load(Ordering::SeqCst);
        dialler
            .publish_on_wire_all(KEY, &WireKey::literal(), b"next", &remote)
            .expect("a put the link carries");
        let stalled = Instant::now() + STALL;
        while heard.load(Ordering::SeqCst) == before {
            assert!(Instant::now() < stalled, "STALL: a put was not heard");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let kept = listener.takes.waits_past_look.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited past a look between puts"
    );
}
