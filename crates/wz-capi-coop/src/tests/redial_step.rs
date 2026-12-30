// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A step waits no longer than its caller said, a dial it begins included: a connect the other end
//! never answers is begun by the step and asked by the steps after it. The open, whose caller waits
//! for a link, waits for such a connect as long as the session gives an endpoint, asleep meanwhile,
//! and is told a refusal as it comes.
//!
//! The step's rule is held twice: over a dial that counts the calls that would have waited, on a
//! clock the test moves, and over the host's sockets against a port that answers no connect, where
//! the call that waited is the kernel's to show.

use std::net::SocketAddr;
#[cfg(target_os = "linux")]
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::time::Duration;

use wz_capi_port::SessionDrive;
use wz_runtime_coop::erased_socket::Present;
use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::session_drive::LinkProto;
use wz_runtime_coop::stream_link::{NoDial, NoListen, StreamDial, StreamEnds, StreamSocket};
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::host;
#[cfg(target_os = "linux")]
use wz_session_core::link::{LinkCause, LinkCauseKind};
use wz_session_core::link_life::LinkPhase;
use wz_session_core::transport_refusal::LinkOpenError;
#[cfg(target_os = "linux")]
use wz_session_core::transport_refusal::Refusal;

#[cfg(target_os = "linux")]
use super::host_links;
use super::sim::SetClock;
use super::{client_config, Stated, LOOPBACK};
use crate::open_source::OpenSource;
#[cfg(target_os = "linux")]
use crate::OpenError;
use crate::{CoopConfig, EngineHold, OpenRetry, OpenUntil, Session};

/// A connection the other end refused, or one it never answers.
struct Unmade {
    to: SocketAddr,
    refused: bool,
}

impl StreamSocket for Unmade {
    type Error = ();
    type Carried = Present;

    fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(0)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: self.to,
            peer: self.to,
        }
    }

    fn write(&self, _bytes: &[u8]) -> Result<usize, ()> {
        Err(())
    }

    fn wait_readable(&self, _timeout_ms: core::ffi::c_int) {}

    fn try_read_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<usize>, ()> {
        Err(())
    }

    fn connected(&mut self) -> Result<bool, ()> {
        if self.refused {
            Err(())
        } else {
            Ok(false)
        }
    }

    fn shutdown(&self) {}
}

/// A dial whose first connection is refused and whose every later one is never answered, counting
/// the calls that waited for a connection and those that began one.
#[derive(Clone, Default)]
struct Counted {
    waited: Arc<AtomicUsize>,
    begun: Arc<AtomicUsize>,
}

impl StreamDial for Counted {
    type Stream = Unmade;
    type Listener = NoListen<Unmade>;

    fn dial(&self, _to: SocketAddr) -> Result<Unmade, LinkOpenError> {
        self.waited.fetch_add(1, Ordering::SeqCst);
        Err(LinkOpenError::Refused)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<Unmade, LinkOpenError> {
        let refused = self.begun.fetch_add(1, Ordering::SeqCst) == 0;
        Ok(Unmade { to, refused })
    }
}

type CountedLinks = <<IpLinks<host::UdpSocket, Counted, NoDial, NoGroups, crate::LinkCount> as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<host::Entropy>;

/// The session `config` makes over `links` on `clock`, none of its links opened.
fn assembled<L, C>(links: L, clock: C, config: Stated) -> EngineHold<Session<L, C>>
where
    L: crate::CoopLinks + crate::LinksEntropy<Source = host::Entropy> + 'static,
    C: ClockSource + Clone + 'static,
{
    let policy = crate::engine::resolve_policy(&config);
    config
        .open_with(|input| {
            Session::assemble(
                links,
                clock,
                host::Entropy,
                input,
                policy,
                crate::OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
        })
        .expect("the session is made")
}

/// A client of `endpoint` that gives it `open_ms` and dials it again under `connect`.
fn client_of(endpoint: String, open_ms: u64, connect: OpenRetry) -> Stated {
    client_config()
        .with(|config| CoopConfig {
            open_timeout_ms: open_ms,
            persistence: crate::OpenPersistence {
                connect,
                ..config.persistence
            },
            ..config
        })
        .dial(vec![endpoint])
}

/// A step bounded at nothing that dials again begins the connection and waits for none, and the
/// steps after it ask that dial and begin no other while it is unanswered. Turned red by a dial
/// made in the call that begins it (`IpLinks::begin_by`), or by a step that begins one again.
#[test]
fn a_step_that_dials_again_begins_the_connection_and_waits_for_none() {
    let dial = Counted::default();
    let links: CountedLinks = IpLinks::<host::UdpSocket, Counted>::new(LOOPBACK, dial.clone())
        .counted_by::<crate::LinkCount>()
        .waited_by_owner()
        .closed()
        .drawing();
    let clock = SetClock(Arc::new(AtomicU64::new(1)));
    let engine = assembled(
        links,
        clock.clone(),
        client_of("tcp/127.0.0.1:7".into(), 3_600_000, OpenRetry::Endless),
    );
    let engine = Session::open_assembled_until(engine, OpenUntil::DialBegun)
        .expect("the session opens with its dial begun");
    let mut steps = 0;
    while dial.begun.load(Ordering::SeqCst) < 2 {
        assert_eq!(
            dial.waited.load(Ordering::SeqCst),
            0,
            "a dial was waited for"
        );
        clock.0.fetch_add(50_000, Ordering::SeqCst);
        SessionDrive::step_once(&*engine, 0).expect("the session dials on");
        steps += 1;
        assert!(steps < 1_000, "the endpoint is never dialled again");
    }
    for _ in 0..20 {
        clock.0.fetch_add(50_000, Ordering::SeqCst);
        SessionDrive::step_once(&*engine, 0).expect("a step asks the dial and goes on");
    }
    assert_eq!(
        (
            dial.waited.load(Ordering::SeqCst),
            dial.begun.load(Ordering::SeqCst)
        ),
        (0, 2),
        "the refused dial and the one under way"
    );
    assert_eq!(engine.dial_phase(), Some(LinkPhase::Dialing { row: 0 }));
}

/// A loopback port of the host whose listener takes one connection it is asked for and, once
/// filled, answers no other.
#[cfg(target_os = "linux")]
struct SilentPort {
    listener: TcpListener,
    held: Vec<TcpStream>,
}

#[cfg(target_os = "linux")]
impl SilentPort {
    /// The port, with room for the one connection its shortest backlog holds.
    fn new() -> Self {
        use std::os::fd::AsRawFd;
        let listener = TcpListener::bind(SocketAddr::from((LOOPBACK, 0))).expect("a loopback port");
        // SAFETY: the descriptor is the live listener's; a second `listen` sets its backlog anew.
        let set = unsafe { libc::listen(listener.as_raw_fd(), 0) };
        assert_eq!(set, 0, "the shortest backlog");
        Self {
            listener,
            held: Vec::new(),
        }
    }

    /// Fill the backlog, so every connect from now on is left unanswered.
    fn fill(&mut self) {
        let at = self.listener.local_addr().expect("its address");
        while let Ok(stream) = TcpStream::connect_timeout(&at, Duration::from_millis(200)) {
            self.held.push(stream);
            assert!(self.held.len() < 16, "the port takes every connection");
        }
    }

    fn endpoint(&self) -> String {
        format!("tcp/{}", self.listener.local_addr().expect("its address"))
    }
}

/// A session whose link went dials a port that answers no connect again, and no step bounded at
/// nothing waits for the answer: each returns with the dial still under way, on a clock that stands
/// still, so a dial a step waited out would be answered as it returns. CONTROL: the first
/// connection, which the port answered. Turned red by a dial the step waits for
/// (`IpLinks::begin_by`), which no step leaves under way.
#[cfg(target_os = "linux")]
#[test]
fn a_step_that_dials_a_silent_port_again_leaves_it_under_way() {
    let mut port = SilentPort::new();
    let clock = SetClock(Arc::new(AtomicU64::new(1)));
    let engine = Session::open_assembled_until(
        assembled(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            clock.clone(),
            client_of(port.endpoint(), 500, OpenRetry::Endless),
        ),
        OpenUntil::DialBegun,
    )
    .expect("the session opens with its dial begun");
    let (first, _) = port.listener.accept().expect("CONTROL: the first dial");
    port.fill();
    drop(first);

    let under_way = || matches!(engine.dial_phase(), Some(LinkPhase::Dialing { .. }));
    let mut lost = false;
    let again = (0..1_000).any(|_| {
        clock.0.fetch_add(10_000, Ordering::SeqCst);
        SessionDrive::step_once(&*engine, 0).expect("the session dials on");
        lost |= !matches!(
            engine.dial_phase(),
            Some(LinkPhase::Dialing { .. } | LinkPhase::Handshaking { .. })
        );
        lost && under_way()
    });
    assert!(again, "no step left the endpoint's next dial under way");
    for _ in 0..20 {
        SessionDrive::step_once(&*engine, 0).expect("a step asks the dial and goes on");
        assert!(under_way(), "the dial was waited out in a step");
    }
}

/// An open of a port that answers no connect is given the session's time for an endpoint and fails
/// as unanswered in it; it sleeps until then, looking at its dial a handful of times and not once a
/// millisecond. Turned red by an open that names another refusal, or by one whose wait names no
/// answer of the dial (`PendingDial::answer_wait`) and so asks it on a tick.
#[cfg(target_os = "linux")]
#[test]
fn an_open_of_a_silent_port_sleeps_for_the_time_the_session_gives_it() {
    let mut port = SilentPort::new();
    port.fill();
    let engine = assembled(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        client_of(port.endpoint(), 400, OpenRetry::Once),
    );
    let came = engine.open_links_until(OpenUntil::LinkUp);
    let Err(OpenError::Unreachable(refusal)) = came else {
        panic!("the open came to {came:?}");
    };
    assert_eq!(refusal.why, Refusal::NoAnswerInTime);
    #[cfg(feature = "push")]
    let polls = engine.link_polls();
    #[cfg(feature = "push")]
    assert!(polls <= 8, "the open looked at its dial {polls} times");
}

/// An open of a port nothing listens on fails with the refusal the other end sent, as it comes:
/// the session's time for an endpoint is an hour, which no run waits out. In a build that tells why
/// (`call-cause`) it carries the number the host gives any program that dials that port. Turned red
/// by a refused connect read as one still under way, or by a number left out or another's.
#[cfg(target_os = "linux")]
#[test]
fn an_open_of_a_refused_port_is_told_the_refusal_as_it_comes() {
    // A number bound by a held connection's near end, which no listener takes meanwhile.
    let listener = TcpListener::bind(SocketAddr::from((LOOPBACK, 0))).expect("a loopback port");
    let near = TcpStream::connect(listener.local_addr().expect("its address")).expect("a stream");
    let engine = assembled(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        client_of(
            format!("tcp/{}", near.local_addr().expect("its address")),
            3_600_000,
            OpenRetry::Once,
        ),
    );
    let came = engine.open_links_until(OpenUntil::LinkUp);
    let Err(OpenError::Unreachable(refusal)) = came else {
        panic!("the open came to {came:?}");
    };
    let told = TcpStream::connect(near.local_addr().expect("its address"))
        .expect_err("nothing listens there")
        .raw_os_error()
        .expect("the host's own number");
    let as_it_came =
        LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::Refused, told));
    assert_eq!(refusal.why, Refusal::Link(as_it_came));
}
