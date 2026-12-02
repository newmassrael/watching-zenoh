// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that listens over the program's transport opens at the build's own limits: the
//! faces it admits and the handshakes it holds at once are the build's values, and its open
//! reserves what they size. An open that is refused says how, in the engine's own words.
//!
//! The session's clock and entropy are the simulated world's (`tests::sim`), under each seed of
//! its list: the program's transport is its links, and the open waits on nothing of the host's.
//!
//! A session whose transport is bound to the test's thread, as an application drives it, opens
//! with a port the program reports listening only at a later step: the open returns with the port
//! under way, and the steps judge it once the program says how its open went.

use std::sync::{Arc, Mutex};

use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{
    AppPort, AppTransport, LockedCall, SessionTransport, TableLock,
};

use super::client_config;
use super::sim::{each_seed, Sim};
use crate::tests::app_links;
use crate::{CoopConfig, CoopEngine};

/// The program's table of links, behind a lock of the test's own.
struct Table(Mutex<AppLinkTable>);

impl TableLock for Table {
    fn lock_with(&self, f: &mut dyn FnMut(&mut AppLinkTable) -> LockedCall) -> LockedCall {
        f(&mut self.0.lock().unwrap())
    }
}

/// A program that takes every link the session asks it to open and writes whatever is sent.
struct Taking;

impl AppPort for Taking {
    fn open(&self, _link: LinkHandle, _kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        ProgramSend::Wrote(bytes.len())
    }

    fn close(&self, _link: LinkHandle) {}
}

/// A listener that dials nothing, at the build's limits (`client_config` states the faces and
/// handshakes the build admits), opens over a program that takes its port; a refusal fails the
/// test with the engine's refusal as it is.
#[test]
fn a_listener_at_the_builds_limits_opens_over_the_programs_transport() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = CoopConfig {
            listen: vec!["tcp/127.0.0.1:7447".to_owned()],
            ..client_config()
        };
        let transport = Arc::new(AppTransport::new(
            Box::new(Table(Mutex::new(AppLinkTable::new()))),
            Box::new(Taking),
        ));
        let links = app_links(SessionTransport::new(transport, &config.limits));
        if let Err(refused) = CoopEngine::open(links, sim.clock(), sim.entropy(), config) {
            panic!("a listener at the build's limits is refused: {refused:?}");
        }
    });
}

/// The ports of a transport an application drives, which only the direct form takes: the round
/// form refuses the mode at the open.
#[cfg(not(wz_round))]
mod under_way {
    use wz_capi_port::{SessionDrive, StepRefused};
    use wz_session_core::app_link_table::ProgramEvent;

    use super::*;
    use crate::OpenPersistence;

    /// The seed the tests of a port under way run on.
    const SEED: u64 = 0x5eed_a11e;

    /// The schemes a port under way is opened over (`udp/` with the udp listener), each with the
    /// remote end of a connection the program accepts on it.
    const SCHEMES: &[(&str, &str)] = &[
        ("tcp", "tcp/198.51.100.3:50000"),
        #[cfg(feature = "udp-listen")]
        ("udp", "udp/198.51.100.3:50000"),
    ];

    /// The port whose open the program of [`Late`] keeps under way; every other is up at once.
    const LATE: &str = "127.0.0.1:7447";

    /// Each port the program of [`Late`] was asked to open, by its locator.
    #[derive(Default)]
    struct Asked(Mutex<Vec<(LinkHandle, String)>>);

    impl Asked {
        /// The handle of the port the program was asked to open for `locator`.
        fn port(&self, locator: &str) -> LinkHandle {
            self.0
                .lock()
                .unwrap()
                .iter()
                .find(|(_, asked)| asked == locator)
                .map(|(handle, _)| *handle)
                .expect("the program was asked to open the port")
        }
    }

    /// A program that answers the open of a port on [`LATE`] as under way, to be reported at a
    /// later step, takes every other link at once, and writes whatever is sent.
    struct Late(Arc<Asked>);

    impl AppPort for Late {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            self.0 .0.lock().unwrap().push((link, locator.to_owned()));
            let port = matches!(
                kind,
                AppLinkKind::StreamListen | AppLinkKind::DatagramListen
            );
            if port && locator.ends_with(LATE) {
                ProgramOpen::Pending
            } else {
                ProgramOpen::Up
            }
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, _link: LinkHandle) {}
    }

    std::thread_local! {
        static MARK: u8 = const { 0 };
    }

    /// The calling thread's word: the address of its own mark, which no other running thread shares,
    /// and never 0.
    fn this_thread() -> usize {
        MARK.with(|mark| core::ptr::from_ref(mark) as usize)
    }

    /// A transport over [`Late`] bound to the test's thread, as the open of a session the
    /// application drives binds it, and what its program was asked; the word it was bound by.
    fn bound_transport() -> (Arc<AppTransport>, Arc<Asked>, usize) {
        let asked = Arc::new(Asked::default());
        let transport = Arc::new(
            AppTransport::new(
                Box::new(Table(Mutex::new(AppLinkTable::new()))),
                Box::new(Late(Arc::clone(&asked))),
            )
            .with_thread_reader(this_thread),
        );
        let word = transport.bind_drive().expect("the test's thread binds");
        (transport, asked, word)
    }

    /// A session that listens on `listen`, with `persistence`, over a bound transport: opened
    /// with its late port under way, which a failed open would have refused.
    fn open_listening(
        sim: &Sim,
        transport: &Arc<AppTransport>,
        listen: Vec<String>,
        persistence: OpenPersistence,
    ) -> crate::EngineHold<CoopEngine<crate::tests::AppLinks, crate::tests::sim::SetClock>> {
        let config = CoopConfig {
            listen,
            persistence,
            ..client_config()
        };
        let links = app_links(SessionTransport::new(Arc::clone(transport), &config.limits));
        match CoopEngine::open(links, sim.clock(), sim.entropy(), config) {
            Ok(engine) => engine,
            Err(refused) => panic!("a port under way refused the open: {refused:?}"),
        }
    }

    /// A port of each kind (`udp/` with the udp listener) the program reports listening only after
    /// the open returned: the open returns with it under way and a step lets it be, a step after the
    /// program reports it up keeps it, and a connection the program accepts on it is taken by the next
    /// step. Turned red by an open that refuses a port under way (`open_port` waiting as `open_link`
    /// does), and by a port asked for no connection once it listens (`LinkSupervisor::accept_at`
    /// never marking it listening).
    #[test]
    fn a_port_reported_up_after_the_open_listens_and_takes_a_connection() {
        for &(scheme, remote) in SCHEMES {
            let sim = Sim::new(SEED);
            let (transport, asked, word) = bound_transport();
            let late = format!("{scheme}/{LATE}");
            let engine = open_listening(
                &sim,
                &transport,
                vec![late.clone()],
                OpenPersistence::default(),
            );
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "{scheme}: under way"
            );
            assert_eq!(engine.listening(), core::slice::from_ref(&late));
            let port = asked.port(&late);
            transport.event(port, ProgramEvent::Connected).unwrap();
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "{scheme}: listening"
            );
            transport.accepted(port, remote).unwrap();
            assert!(
                !transport.with(|table| table.rests()),
                "CONTROL: {scheme}: the connection waits for the session"
            );
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            assert!(
                transport.with(|table| table.rests()),
                "{scheme}: the step took the connection"
            );
            drop(engine);
            transport.release_drive(word);
        }
    }

    /// A port of each kind (`udp/` with the udp listener) the program reports failed after the open
    /// returned, which the open requires (zenoh-pico's default): the step that hears it ends the
    /// session, and every step after it is refused as closed. The CONTROL is the step before the
    /// report. Turned red by a refused port passed over whatever the open required
    /// (`Core::port_refused`), and by a refusal no step judges (`LinkSupervisor::accept_at`
    /// answering it as broken).
    #[test]
    fn a_required_port_the_program_fails_after_the_open_ends_the_session() {
        for &(scheme, _) in SCHEMES {
            let sim = Sim::new(SEED);
            let (transport, asked, word) = bound_transport();
            let late = format!("{scheme}/{LATE}");
            let engine = open_listening(
                &sim,
                &transport,
                vec![late.clone()],
                OpenPersistence::default(),
            );
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "CONTROL: {scheme}: under way"
            );
            transport
                .event(asked.port(&late), ProgramEvent::Closed)
                .unwrap();
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Err(StepRefused::Closed),
                "{scheme}: the required port failed"
            );
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Err(StepRefused::Closed)
            );
            drop(engine);
            transport.release_drive(word);
        }
    }

    /// A port the open does not require, which the program reports failed after the open returned,
    /// is passed over while the session holds another port, which it goes on listening on; with no
    /// other port, endpoint or group left the session ends, as an open with nothing to open fails.
    /// The CONTROL is the two ports listened on before the report. Turned red by a port not required
    /// that ends the session it leaves a port to (`Core::port_refused` reading the requirement
    /// alone), and by one that leaves the session with nothing to open and running.
    #[test]
    fn a_port_not_required_that_fails_after_the_open_is_passed_over_while_another_stands() {
        let not_required = OpenPersistence {
            listen_required: false,
            ..OpenPersistence::default()
        };
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let late = format!("tcp/{LATE}");
        let other = "tcp/127.0.0.1:7448".to_owned();
        let engine = open_listening(
            &sim,
            &transport,
            vec![late.clone(), other.clone()],
            not_required,
        );
        assert_eq!(
            engine.listening(),
            [late.clone(), other.clone()],
            "CONTROL: both ports"
        );
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            engine.listening(),
            [other],
            "the failed port is passed over"
        );
        drop(engine);
        transport.release_drive(word);

        let (transport, asked, word) = bound_transport();
        let engine = open_listening(&sim, &transport, vec![late.clone()], not_required);
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "a session left with nothing to open ends"
        );
        drop(engine);
        transport.release_drive(word);
    }
}
