// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The features that hold more than one link, face or session, in the form of one thread
//! (`row_callback::OneThread`): no read task starts, and each session is opened, called and read
//! on one thread of its own, as a program of one thread drives it ([`OwnThread`]). Each test is the
//! twin of a test of `threads` the module of its feature holds; the sessions are the engine against
//! itself over loopback, or over a group the program's transport carries.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::EngineHold;
use wz_capi_port::SessionDrive;
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
use wz_session_core::sink::SampleRef;

/// A call the test hands a session's thread.
type Handed<E> = Box<dyn FnOnce(&E) + Send>;

/// A session of one thread on a thread of its own: opened there, read there between the calls the
/// test hands it, each run between two reads as a program's own calls are, and closed there once
/// it is let go of.
pub(super) struct OwnThread<E: SessionDrive> {
    calls: Option<Sender<Handed<E>>>,
    thread: Option<JoinHandle<()>>,
}

impl<E: SessionDrive> OwnThread<E> {
    /// The session `open` opens, on a thread of its own: back once it is open.
    pub(super) fn open(open: impl FnOnce() -> EngineHold<E> + Send + 'static) -> Self {
        let (calls, handed) = mpsc::channel::<Handed<E>>();
        let (opened, told) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let engine = open();
            let _ = opened.send(());
            loop {
                match handed.try_recv() {
                    Ok(call) => call(&engine),
                    Err(TryRecvError::Empty) => {
                        let _ = SessionDrive::read(&*engine, false);
                    }
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            SessionDrive::close(&*engine);
        });
        told.recv().expect("the session opens on its thread");
        Self {
            calls: Some(calls),
            thread: Some(thread),
        }
    }

    /// `call` handed to the session's thread and run there between two of its reads: what it
    /// hands back arrives on the receiver once it returned.
    pub(super) fn hand<R: Send + 'static>(
        &self,
        call: impl FnOnce(&E) -> R + Send + 'static,
    ) -> Receiver<R> {
        let (answer, answered) = mpsc::channel();
        let handed: Handed<E> = Box::new(move |engine| {
            let _ = answer.send(call(engine));
        });
        self.calls
            .as_ref()
            .expect("a session's thread takes calls until it is let go of")
            .send(handed)
            .expect("the session's thread runs");
        answered
    }

    /// [`Self::hand`], waited for.
    pub(super) fn call<R: Send + 'static>(&self, call: impl FnOnce(&E) -> R + Send + 'static) -> R {
        self.hand(call)
            .recv()
            .expect("the session's thread ran the call")
    }
}

impl<E: SessionDrive> Drop for OwnThread<E> {
    fn drop(&mut self) {
        // Its calls let go of, the thread reads no more, closes the session and ends.
        drop(self.calls.take());
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            if !std::thread::panicking() {
                ended.expect("the session's thread ends without a panic");
            }
        }
    }
}

/// Wait, for at most ten seconds, until `done`: each session reads on its own thread, so the test
/// only asks.
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done() {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A subscriber of `session` on `pattern`, and what `read` takes of each sample it hears.
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
fn hearing<E, T>(
    session: &OwnThread<E>,
    pattern: &'static str,
    read: fn(&SampleRef<'_>) -> T,
) -> Arc<std::sync::Mutex<Vec<T>>>
where
    E: SessionDrive + wz_capi_port::SessionApi<Callbacks = wz_capi_port::PortCallbacks>,
    T: Send + 'static,
{
    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;

    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let into = Arc::clone(&heard);
    session.call(move |engine| {
        engine
            .declare_entity_on_wire(
                pattern,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(read(sample));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
    });
    heard
}

/// The payload of a sample.
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
fn payload(sample: &SampleRef<'_>) -> Vec<u8> {
    sample.payload.to_vec()
}

/// `session` puts `payload` on `keyexpr`, named as the literal, for the peers alone.
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
fn put<E>(session: &OwnThread<E>, keyexpr: &'static str, payload: &'static [u8])
where
    E: SessionDrive + wz_capi_port::SessionApi,
{
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;

    session.call(move |engine| {
        engine
            .publish_on_wire_all(
                keyexpr,
                &WireKey::literal(),
                payload,
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the session carries");
    });
}

#[cfg(feature = "listen")]
mod listen {
    use std::io::Read;
    use std::net::TcpStream;
    use std::time::Duration;

    #[cfg(feature = "link-admission")]
    use super::super::{admitting, open_with_policy};
    use super::super::{client_config, config_zid, open_with, Engine};
    use super::{eventually, hearing, payload, put, OwnThread};
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    /// A session of one thread that listens on a loopback port the kernel picks and dials nothing,
    /// with the endpoint it is bound to. `tune` states what a test changes.
    fn listening(
        zid: u8,
        tune: impl FnOnce(&mut crate::tests::Stated) + Send + 'static,
    ) -> (OwnThread<Engine>, String) {
        let session = OwnThread::open(move || {
            let mut config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(zid),
                    ..config
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]);
            tune(&mut config);
            open_with(config)
        });
        let endpoint = session.call(|engine| {
            crate::tests::listened(&engine)
                .pop()
                .expect("one port is bound")
        });
        (session, endpoint)
    }

    /// [`listening`] under `policy`, which tunes nothing else.
    #[cfg(feature = "link-admission")]
    fn listening_under(
        zid: u8,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> (OwnThread<Engine>, String) {
        let session = OwnThread::open(move || {
            open_with_policy(
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        zid: config_zid(zid),
                        ..config
                    })
                    .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
                policy,
            )
        });
        let endpoint = session.call(|engine| {
            crate::tests::listened(&engine)
                .pop()
                .expect("one port is bound")
        });
        (session, endpoint)
    }

    /// [`client`] under `policy`.
    #[cfg(feature = "link-admission")]
    fn client_under(
        endpoint: &str,
        zid: u8,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> OwnThread<Engine> {
        let endpoint = endpoint.to_owned();
        OwnThread::open(move || {
            open_with_policy(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(zid),
                        ..config
                    })
                    .dial(vec![endpoint]),
                policy,
            )
        })
    }

    /// A client session of one thread that dials `endpoint`.
    fn client(endpoint: &str, zid: u8) -> OwnThread<Engine> {
        let endpoint = endpoint.to_owned();
        OwnThread::open(move || {
            open_with(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(zid),
                        ..config
                    })
                    .dial(vec![endpoint]),
            )
        })
    }

    fn faces_up(session: &OwnThread<Engine>) -> usize {
        session.call(|engine| engine.faces_up())
    }

    /// A raw connection to the port `endpoint` names, which never speaks.
    fn connect(endpoint: &str) -> TcpStream {
        let port = endpoint
            .rsplit(':')
            .next()
            .expect("an endpoint with a port");
        TcpStream::connect(format!("127.0.0.1:{port}")).expect("the port accepts")
    }

    /// Whether the other end has closed `stream` within `within`: a read that returns end of
    /// stream, past what the other end wrote before it. A stream still open is a read that times
    /// out.
    fn closed_by_peer(stream: &mut TcpStream, within: Duration) -> bool {
        stream
            .set_read_timeout(Some(within))
            .expect("a read timeout");
        let mut buf = [0u8; 64];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }

    /// A listener of one thread takes two clients of one thread, hears what each puts, and holds
    /// the other when one goes: its own reads accept the links, answer their handshakes and
    /// dispatch, with no read task. The CONTROL is the listener before any client, which holds no
    /// face. Twin of `listen::a_listener_hears_and_asks_every_client_it_has_taken`.
    #[test]
    fn a_listener_of_one_thread_takes_its_clients_and_hears_them() {
        let (listener, endpoint) = listening(0xa1, |_| {});
        assert_eq!(
            faces_up(&listener),
            0,
            "CONTROL: a listener holds no face until a peer comes"
        );
        let heard = hearing(&listener, "demo/l/**", payload);
        let first = client(&endpoint, 0xc1);
        let second = client(&endpoint, 0xc2);
        eventually("the listener to hold both faces", || {
            faces_up(&listener) == 2
        });
        put(&first, "demo/l/x", b"from-first");
        put(&second, "demo/l/x", b"from-second");
        eventually("the listener to hear both", || {
            heard.lock().unwrap().len() == 2
        });
        let mut payloads = heard.lock().unwrap().clone();
        payloads.sort();
        assert_eq!(payloads, [b"from-first".to_vec(), b"from-second".to_vec()]);

        drop(first);
        eventually("the lost client's face to go", || faces_up(&listener) == 1);
        put(&second, "demo/l/x", b"after-the-first");
        eventually("the listener to hear the client left", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|got| got == b"after-the-first")
        });
    }

    /// A read of a listener of one thread steps the face of a client that is up with no look at the
    /// face's life while the step tells the life nothing and its entry has not come, and looks at it
    /// once its entry is armed. The read's pass reads the clock once, with nothing of the life read.
    /// A read that steps the face with no look comes within a few reads of the link coming up.
    /// Turned red by a turn that looks at every face it steps (`Session::row_turn`'s `looks`),
    /// or that does not look at a face whose entry came.
    #[test]
    fn a_read_of_one_thread_looks_at_a_face_only_where_its_life_is_due() {
        use std::sync::atomic::Ordering;
        /// The reads the listener is given to come to one that looks at no face.
        const READS: usize = 50;
        let (listener, endpoint) = listening(0xa1, |_| {});
        let _client = client(&endpoint, 0xc1);
        eventually("the listener to hold the client's face", || {
            faces_up(&listener) == 1
        });
        let (quiet, looked) = listener.call(|engine| {
            let counts = |engine: &Engine| {
                (
                    engine.takes.face_turns.load(Ordering::SeqCst),
                    engine.takes.quiet_steps.load(Ordering::SeqCst),
                )
            };
            let mut quiet = false;
            for _ in 0..READS {
                let (turns, steps) = counts(engine);
                let _ = wz_capi_port::SessionDrive::read(engine, false);
                let (turned, stepped) = counts(engine);
                if turned == turns && stepped > steps {
                    quiet = true;
                    break;
                }
            }
            engine.arm_lives_past_the_dial_role();
            let (turns, _) = counts(engine);
            let _ = wz_capi_port::SessionDrive::read(engine, false);
            (quiet, counts(engine).0 - turns)
        });
        assert!(
            quiet,
            "a read stepped the client's face with no look within {READS} reads"
        );
        assert_eq!(
            looked, 1,
            "the read after the entry was armed looked at the client's face"
        );
    }

    /// A put of a listener of one thread that dials nothing reaches each of the two clients it
    /// took. Without `face-send-places`, as the zenoh-pico preset's peer, the faces share the
    /// session's lock as their one send place and the put is one leg that reaches both, as
    /// zenoh-pico's put writes every peer under its one transmit lock
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock(`); with it
    /// each face is sent a leg of its own, the listener's dial role, which holds no link, at rest.
    /// CONTROL: the walk of a publish reaches both faces before the put is made. Turned red by a
    /// put of the shared place that holds the dial role's place alone (the dial role's
    /// `Session::on_faces`, which answers `Ok(0)` where that place holds no link) or reaches
    /// its faces through a held wire (`FaceTx::held_wire` answering `Some`): neither client hears
    /// it. The count of legs is turned red by a shared place that hands each face a leg.
    #[test]
    fn a_put_of_a_listener_of_one_thread_reaches_every_face_it_took() {
        let (listener, endpoint) = listening(0xa1, |_| {});
        let first = client(&endpoint, 0xc1);
        let second = client(&endpoint, 0xc2);
        let heard_first = hearing(&first, "demo/all/**", payload);
        let heard_second = hearing(&second, "demo/all/**", payload);
        eventually("the listener to hold both faces", || {
            faces_up(&listener) == 2
        });
        let (legs, reached) = listener.call(|engine| engine.legs_of_a_publish());
        assert_eq!(reached, 2, "CONTROL: a publish's legs reach both faces");
        assert_eq!(
            legs,
            if cfg!(wz_one_send_place) { 1 } else { 2 },
            "one leg where the faces share one send place, one for each face where each has its own"
        );
        put(&listener, "demo/all/x", b"to-every-face");
        eventually("both clients to hear the listener's put", || {
            [&heard_first, &heard_second].iter().all(|heard| {
                heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|got| got == b"to-every-face")
            })
        });
    }

    /// An operation of a listener of one thread holds no face's send place across its sends,
    /// whether the faces share the session's lock as their one place or each keeps its own
    /// (`face-send-places`): inside it, each face of the two clients it took is reached by a try
    /// of that face's own place, which finds the place free. CONTROL: the listener holds both
    /// faces. Turned red by an operation that takes the faces' places before the session's lock
    /// (`Session::live_on_link` holding every face), which a send then reaches through a held
    /// wire and a try finds held. Twin of
    /// `listen::an_operation_holds_no_face_place_and_tries_each_as_it_sends`.
    #[test]
    fn an_operation_of_a_listener_of_one_thread_holds_no_face_place() {
        let (listener, endpoint) = listening(0xa1, |_| {});
        let _first = client(&endpoint, 0xc1);
        let _second = client(&endpoint, 0xc2);
        eventually("the listener to hold both faces", || {
            faces_up(&listener) == 2
        });
        let (reached, held) = listener.call(|engine| {
            (
                engine.faces_reached_by_an_operation(),
                engine.places_held_by_an_operation(),
            )
        });
        assert_eq!(
            reached,
            (0, 2),
            "each face is reached by a try of its own place, through no held wire"
        );
        assert_eq!(
            held,
            (0, 2),
            "each face whose place holds a link is free inside the operation"
        );
    }

    /// A node of one thread dialled twice by one peer of one thread holds the first link and
    /// refuses the second: each end holds one face, and keeps it, and the link carries a put. Twin
    /// of `one_face::a_second_dial_to_a_node_the_session_holds_is_refused`. The refusal is the
    /// link admission's (`link-admission`), which only a session whose policy of that name is on
    /// makes (`a_second_dial_to_a_node_of_one_thread_is_a_face_of_its_own_without_the_admission`).
    #[cfg(feature = "link-admission")]
    #[test]
    fn a_second_dial_to_a_node_of_one_thread_is_refused() {
        let policy = admitting();
        let (listener, endpoint) = listening_under(0xa1, policy);
        let dialler = client_under(&endpoint, 0xc1, policy);
        eventually("the first link", || {
            faces_up(&listener) == 1 && faces_up(&dialler) == 1
        });
        let again = endpoint.clone();
        assert!(
            dialler.call(move |engine| engine.attach_face(&again).is_ok()),
            "the second dial reaches the port"
        );
        eventually("the second link to be decided", || {
            faces_up(&listener) == 1 && faces_up(&dialler) == 1
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            (faces_up(&listener), faces_up(&dialler)),
            (1, 1),
            "each end holds one face and keeps it"
        );
        let heard = hearing(&listener, "demo/one/**", payload);
        put(&dialler, "demo/one/x", b"over-the-one");
        eventually("the listener to hear the dialler", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|got| got == b"over-the-one")
        });
    }

    /// A node of one thread dialled twice by one peer of one thread, under the `link-admission`
    /// policy off, upstream's, in every build, takes the second link as a face of its own, as
    /// each link is a peer of zenoh-pico's own
    /// (`vendor/zenoh-pico/src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(`):
    /// each end holds two faces and keeps them, and a put of the dialler reaches the listener. The
    /// CONTROL is the first link alone, one face at each end. Twin, under the policy on, of
    /// `a_second_dial_to_a_node_of_one_thread_is_refused`. Turned red by a link asked about in
    /// its handshake, or judged by the faces, though the session admits nothing.
    #[test]
    fn a_second_dial_to_a_node_of_one_thread_is_a_face_of_its_own_without_the_admission() {
        let (listener, endpoint) = listening(0xa1, |_| {});
        let dialler = client(&endpoint, 0xc1);
        eventually("CONTROL: the first link, one face at each end", || {
            faces_up(&listener) == 1 && faces_up(&dialler) == 1
        });
        let again = endpoint.clone();
        assert!(
            dialler.call(move |engine| engine.attach_face(&again).is_ok()),
            "the second dial reaches the port"
        );
        eventually("the second link to come up at both ends", || {
            faces_up(&listener) == 2 && faces_up(&dialler) == 2
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            (faces_up(&listener), faces_up(&dialler)),
            (2, 2),
            "each end holds both links as faces and keeps them"
        );
        let heard = hearing(&listener, "demo/two/**", payload);
        put(&dialler, "demo/two/x", b"over-both");
        eventually("the listener to hear the dialler", || {
            heard.lock().unwrap().iter().any(|got| got == b"over-both")
        });
    }

    /// A connection that arrives when a listener of one thread holds as many faces as it may is
    /// closed, told why first under the session's `link-refusal` policy, and the face it holds
    /// stands: the face table gives the link no row. CONTROL: with room for another face the
    /// connection is kept, its handshake under way. Twin of
    /// `listen::a_connection_past_max_faces_is_closed_unread`. Turned red by a take of a face
    /// past `max_faces` (`AddedFaces::take_face`), or an accept that makes a link's session where
    /// the table gave no row (`Session::accept_links`).
    #[test]
    fn a_connection_past_max_faces_is_closed_by_a_listener_of_one_thread() {
        let (full, endpoint) = listening(0xa1, |config| config.max_faces = 1);
        let held = client(&endpoint, 0xc1);
        eventually("the one face to be up", || faces_up(&full) == 1);
        let mut over = connect(&endpoint);
        assert!(
            closed_by_peer(&mut over, Duration::from_secs(3)),
            "the listener is full, so it closes the connection"
        );
        assert_eq!(faces_up(&full), 1, "and the face it holds stands");
        drop(held);

        let (roomy, endpoint) = listening(0xa2, |config| config.max_faces = 2);
        let _held = client(&endpoint, 0xc2);
        eventually("the one face to be up", || faces_up(&roomy) == 1);
        let mut kept = connect(&endpoint);
        assert!(
            !closed_by_peer(&mut kept, Duration::from_millis(300)),
            "CONTROL: with room for another face the connection is kept"
        );
    }

    /// A connection that never speaks to a listener of one thread is let go of once the bound of
    /// its handshake passes, and the one row the face table has takes the next connection: the
    /// face's going lets go of what its row's place held, then its record. CONTROL: inside the
    /// bound the connection is kept. Twin of
    /// `listen::a_connection_that_never_speaks_is_let_go_when_the_bound_passes`. Turned red by a
    /// going the read's look at the life does not carry out (`Effects::removes` in
    /// `Session::look`): the row stays taken and the client after it is closed unread.
    #[test]
    fn a_connection_that_never_speaks_to_a_listener_of_one_thread_is_let_go_at_the_bound() {
        let (listener, endpoint) = listening(0xa1, |config| {
            config.max_faces = 1;
            config.timeouts.accepting_inactivity_ms = 300;
        });
        let mut silent = connect(&endpoint);
        assert!(
            !closed_by_peer(&mut silent, Duration::from_millis(100)),
            "CONTROL: inside the bound the connection is kept"
        );
        assert!(
            closed_by_peer(&mut silent, Duration::from_secs(3)),
            "past the bound the listener closes it"
        );
        let _client = client(&endpoint, 0xc1);
        eventually("a client to be taken in the row it let go of", || {
            faces_up(&listener) == 1
        });
    }

    /// A listener of one thread with room for one face takes a second client in the place of the
    /// first once it went, and hears it: the row the first face's going let go of is made anew for
    /// the next link. CONTROL: the first client is heard. Turned red by a going that keeps the
    /// face's record (`FaceLinks::remove_face` in `Session::look`), or a row whose place a
    /// link taken after it finds still holding the last one's (`DirectFace::clear`).
    #[test]
    fn a_listener_of_one_thread_takes_a_client_in_the_place_of_one_that_went() {
        let (listener, endpoint) = listening(0xa1, |config| config.max_faces = 1);
        let heard = hearing(&listener, "demo/r/**", payload);
        let first = client(&endpoint, 0xc1);
        eventually("the first face", || faces_up(&listener) == 1);
        put(&first, "demo/r/x", b"from-first");
        eventually("CONTROL: the first client heard", || {
            heard.lock().unwrap().iter().any(|got| got == b"from-first")
        });
        drop(first);
        eventually("the first face to go", || faces_up(&listener) == 0);
        let second = client(&endpoint, 0xc2);
        eventually("the second face, in the first one's row", || {
            faces_up(&listener) == 1
        });
        put(&second, "demo/r/x", b"from-second");
        eventually("the second client heard", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|got| got == b"from-second")
        });
    }
}

#[cfg(all(feature = "shared-key-ids", feature = "listen"))]
mod shared_key_ids {
    use std::sync::Arc;

    use crate::tests::host_links;
    use wz_capi_port::WireKey;
    use wz_runtime_posix::host;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::{KeyWireForm, SessionPolicy};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::shared_key_ids::KeyIds;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    use super::super::{client_config, config_zid, Engine, LOOPBACK};
    use super::{eventually, hearing, OwnThread};
    use crate::{CoopConfig, EngineHold, OpenKeyIds};

    /// A session of `config` holding a dictionary of a key and a key below it, which names keys
    /// by their ids on the wire.
    fn keyed(config: crate::tests::Stated) -> EngineHold<Engine> {
        let ids = Arc::new(
            KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("a valid dictionary"),
        );
        let mut policy = SessionPolicy::defaults();
        policy
            .select_key_wire_form(KeyWireForm::Shared)
            .expect("a host build allows every value of the key-wire form");
        Engine::open_made_in(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            config,
            policy,
            OpenKeyIds::shared(ids),
            crate::arena::OpenStorage {
                memory: &crate::arena::AllocatorMemory,
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .expect("the session opens")
    }

    /// The key of a sample.
    fn key(sample: &SampleRef<'_>) -> String {
        sample.keyexpr.to_owned()
    }

    /// A put by an id of the dictionary both ends hold, alone and with a suffix, reaches a
    /// listener of one thread from a client of one thread, the id read by the listener's own
    /// reads. Twin of `shared_key_ids::a_put_by_a_shared_id_reaches_a_session_that_holds_the_dictionary`.
    #[test]
    fn a_put_by_a_shared_id_reaches_a_listener_of_one_thread() {
        let listener = OwnThread::open(|| {
            keyed(
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        zid: config_zid(0xa1),
                        ..config
                    })
                    .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
            )
        });
        let endpoint = listener.call(|engine| {
            crate::tests::listened(&engine)
                .pop()
                .expect("one port is bound")
        });
        let heard = hearing(&listener, "lab/**", key);
        let client = OwnThread::open(move || {
            keyed(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(0xc1),
                        ..config
                    })
                    .dial(vec![endpoint]),
            )
        });
        eventually("the listener to hold the client's face", || {
            listener.call(|engine| engine.faces_up()) == 1
        });
        client.call(|engine| {
            let remote = PublishOptions::put().with_locality(Locality::Remote);
            engine
                .publish_on_wire_all(
                    "lab/rig/alpha",
                    &WireKey::aliased(41, None),
                    b"one",
                    &remote,
                )
                .expect("a put the link carries");
            engine
                .publish_on_wire_all(
                    "lab/rig/gamma",
                    &WireKey::aliased(40, Some("/gamma".to_owned())),
                    b"two",
                    &remote,
                )
                .expect("a put the link carries");
        });
        eventually("the listener to hear both puts", || {
            heard.lock().unwrap().len() == 2
        });
        assert_eq!(*heard.lock().unwrap(), ["lab/rig/alpha", "lab/rig/gamma"]);
    }
}

#[cfg(all(feature = "group", feature = "app-transport"))]
mod group {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{PeerLists, SessionApi, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;

    use super::super::group_stack::{member_config, open_member, Network, GROUP};
    use super::{eventually, hearing, payload, put, OwnThread};
    use crate::CoopConfig;

    /// Two members of one thread, each on a thread of its own, learn each other by their JOINs,
    /// which each one's reads beacon and take, and a put of the first crosses the group; the second,
    /// closed, tells the group it leaves, which the first hears. A put is heard once: its leg to
    /// the group is one, whatever the session's faces (turned red by a group leg sent with each
    /// face's). Twin of
    /// `group::two_members_learn_each_other_by_their_joins_and_a_put_crosses_the_group`.
    #[test]
    fn two_members_of_one_thread_learn_each_other_and_a_put_crosses_the_group() {
        let network = Arc::new(Network::default());
        let member = |id: u8| {
            let network = Arc::clone(&network);
            OwnThread::open(move || {
                open_member(&network, id, member_config(id, GROUP)).expect("the member joins")
            })
        };
        let first = member(1);
        let second = member(2);
        assert_eq!(
            (network.joins_of(1), network.joins_of(2)),
            (1, 1),
            "each session asked its stack to join the group once"
        );
        eventually("each member to list the other", || {
            first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
                && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
        });
        assert!(
            network.beacons_of(1) > 0 && network.beacons_of(2) > 0,
            "each member's reads beaconed its JOIN"
        );

        let heard = hearing(&second, "demo/group/**", payload);
        put(&first, "demo/group/a", b"over-the-group");
        eventually("the second member to hear the put", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|got| got == b"over-the-group")
        });
        // A put reaches the group once, whatever faces it is sent on beside the group: a second put,
        // heard in the first member's order after every copy of the first, closes the count.
        put(&first, "demo/group/b", b"after-it");
        eventually("the second member to hear the second put", || {
            heard.lock().unwrap().iter().any(|got| got == b"after-it")
        });
        assert_eq!(
            heard
                .lock()
                .unwrap()
                .iter()
                .filter(|got| *got == b"over-the-group")
                .count(),
            1,
            "the first put is heard once"
        );

        drop(second);
        assert_eq!(
            network.leaves.load(Ordering::SeqCst),
            1,
            "the closed session's stack left the group"
        );
        eventually("the first member to lose the second", || {
            first.call(|engine| engine.group_member_zids()).is_empty()
        });
    }

    /// A put of a member of one thread reaches the group once, written under the take that decides
    /// it where each face's leg is sent apart, and by the one leg where the faces share one send
    /// place: one datagram of the member's carries it. Turned red by a put written on no group's
    /// row (`Session::put_on_faces` without its groups), or on the group by two paths.
    #[test]
    fn a_put_of_a_member_of_one_thread_reaches_the_group_once() {
        let network = Arc::new(Network::default());
        let member = {
            let network = Arc::clone(&network);
            OwnThread::open(move || {
                open_member(&network, 1, member_config(1, GROUP)).expect("the member joins")
            })
        };
        put(&member, "demo/group/once", b"put-once");
        let carried = network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .filter(|(from, datagram)| {
                *from == 1
                    && datagram
                        .windows(b"put-once".len())
                        .any(|at| at == b"put-once")
            })
            .count();
        assert_eq!(carried, 1, "one datagram of the member's carries the put");
    }

    /// A put of a member of one thread is one write: the session taken once to decide it, the
    /// group's row's send place held once, and no face's send place tried where each face's leg is
    /// sent apart. Counted inside one call on the member's thread, which no read steps meanwhile.
    /// The first put, the CONTROL, takes the group's first JOIN out ahead of it. Turned red by a put
    /// that takes the session again after its decision, by a group's leg written beside a face's
    /// (`Session::put_on_faces`, `Session::fan_out_leg`), or by a face's place tried on a
    /// session that holds no link. Twin of `group::a_put_on_a_group_session_is_one_write`.
    #[test]
    fn a_put_of_a_member_of_one_thread_is_one_write() {
        let network = Arc::new(Network::default());
        let member = {
            let network = Arc::clone(&network);
            OwnThread::open(move || {
                open_member(&network, 1, member_config(1, GROUP)).expect("the member joins")
            })
        };
        put(&member, "demo/group/first", b"control");
        let (took, held, tried) = member.call(|engine| {
            let counts = || {
                #[cfg(wz_face_places)]
                let tried = engine.takes.place_tries.load(Ordering::Relaxed);
                #[cfg(not(wz_face_places))]
                let tried = 0usize;
                (
                    engine.takes.core.load(Ordering::SeqCst),
                    engine.takes.group_places_held.load(Ordering::Relaxed),
                    tried,
                )
            };
            let before = counts();
            engine
                .publish_on_wire_all(
                    "demo/group/a",
                    &WireKey::literal(),
                    b"one-write",
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put the group carries");
            let after = counts();
            (
                after.0.saturating_sub(before.0),
                after.1.saturating_sub(before.1),
                after.2.saturating_sub(before.2),
            )
        });
        assert_eq!(took, 1, "the session was taken once");
        assert_eq!(held, 1, "the group's row's send place was held once");
        assert_eq!(tried, 0, "no face's send place was tried");
    }

    /// A publisher's plain put of a member of one thread is one write: answered `Sent` by the one
    /// take that decides it, with no `NotPlain` left to the general publish. Counted inside one call
    /// on the member's thread, which no read steps meanwhile. Twin of
    /// `group::a_plain_put_on_a_group_session_is_one_write`.
    #[test]
    fn a_plain_put_of_a_member_of_one_thread_is_one_write() {
        let network = Arc::new(Network::default());
        let member = {
            let network = Arc::clone(&network);
            OwnThread::open(move || {
                open_member(&network, 1, member_config(1, GROUP)).expect("the member joins")
            })
        };
        let (control, answered, took) = member.call(|engine| {
            use wz_capi_port::{FilterPlane, FilteredPut};
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/group/plain",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            let params = PublishOptions::put()
                .plain_put_params()
                .expect("a plain put");
            let control = engine.put_plain_filtered(filter, b"control", &params);
            let before = engine.takes.core.load(Ordering::SeqCst);
            let answered = engine.put_plain_filtered(filter, b"plain", &params);
            let took = engine
                .takes
                .core
                .load(Ordering::SeqCst)
                .saturating_sub(before);
            (
                control == FilteredPut::Sent(Ok(0)),
                answered == FilteredPut::Sent(Ok(0)),
                took,
            )
        });
        assert!(control, "CONTROL: the first plain put is sent");
        assert!(
            answered,
            "the plain put is sent by its own leg, not left to the general publish"
        );
        assert_eq!(took, 1, "the session was taken once");
    }

    /// A member of one thread that joins a group after another declared a keyexpr on it asks the
    /// group for its members' keyexprs as it comes up, from its own reads, and so takes a put named
    /// by that declaration, which it never heard declared. Turned red by a read that leaves a
    /// join's ask owed (`Groups::ask_group` in `Session::group_last`). Twin of
    /// `group::mapped::a_put_by_a_declared_keyexpr_reaches_a_member_that_asked_for_it`.
    #[test]
    fn a_member_of_one_thread_that_joins_late_asks_the_group_for_its_keyexprs() {
        let network = Arc::new(Network::default());
        let mapped = |id: u8| {
            let network = Arc::clone(&network);
            OwnThread::open(move || {
                let mut config = member_config(id, GROUP);
                config.groups[0].declarations = GroupDeclarations::Mapped;
                open_member(&network, id, config).expect("the member joins")
            })
        };
        let first = mapped(1);
        let held = first.call(|engine| {
            engine
                .acquire_keyexpr("demo/mapped/b")
                .expect("a session with ids left declares a keyexpr")
        });
        let id = crate::tests::held_mapping(&held);
        let second = mapped(2);
        eventually("each member to list the other", || {
            first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
                && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
        });
        let heard = hearing(&second, "demo/mapped/**", payload);
        eventually("a put by the declaration to reach the second", || {
            first.call(move |engine| {
                engine
                    .publish_on_wire_all(
                        "demo/mapped/b",
                        &WireKey::aliased(id, None),
                        b"by-its-declaration",
                        &PublishOptions::put().with_locality(Locality::Remote),
                    )
                    .expect("a put the group carries");
            });
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|got| got == b"by-its-declaration")
        });
        first.call(move |engine| held.release(engine));
    }

    /// A member of one thread whose stack loses its group link joins the group again a redial
    /// period later, its new session built in the place of the read slot its first join was
    /// given: the members learn each other again and a put crosses the group joined again, and
    /// the member made one place for the group's session in all. Turned red by a join again that
    /// gives the group's session a place of its own (`GroupFaces::join_group`). Twin of
    /// `group::a_member_whose_group_link_is_lost_joins_the_group_again`.
    #[test]
    fn a_member_of_one_thread_whose_group_link_is_lost_joins_again_in_the_same_place() {
        let network = Arc::new(Network::default());
        let member = |id: u8| {
            let network = Arc::clone(&network);
            OwnThread::open(move || {
                let config = member_config(id, GROUP).with(|config| CoopConfig {
                    limits: crate::tests::rejoined_after(100),
                    ..config
                });
                open_member(&network, id, config).expect("the member joins")
            })
        };
        let first = member(1);
        let second = member(2);
        eventually("each member to list the other", || {
            first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
                && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
        });
        assert_eq!(network.joins_of(2), 1);
        assert_eq!(
            second.call(|engine| engine.group_places_made()),
            1,
            "CONTROL: the first join made the group's place"
        );

        network.cut(2);
        eventually(
            "the second member's stack to be asked to join again",
            || network.joins_of(2) == 2,
        );
        eventually("each member to list the other again", || {
            first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
                && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
        });
        let heard = hearing(&second, "demo/group/**", payload);
        eventually("a put to cross the group joined again", || {
            put(&first, "demo/group/b", b"after-the-loss");
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|got| got == b"after-the-loss")
        });
        assert_eq!(network.joins_of(2), 2, "joined again once, and only once");
        assert_eq!(
            second.call(|engine| engine.group_places_made()),
            1,
            "the join again built its session in the place of the first"
        );
    }

    /// A build that holds a group or unicast links, not both (no `multicast-beside-unicast`), opens
    /// a session whose transport is one group and refuses, by the group's row and before its stack
    /// is asked to join anything, one that names an endpoint to dial or to listen on beside it.
    /// The CONTROL is the same member with the group alone, which joins. Turned red by an open that
    /// joins the group and dials beside it, or one that asks the stack before it refuses.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    #[test]
    fn a_group_beside_a_unicast_endpoint_is_refused_before_it_is_joined() {
        use crate::{EndpointAt, EndpointRefusal, OpenError, Refusal};

        let network = Arc::new(Network::default());
        let alone = Arc::clone(&network);
        let held = OwnThread::open(move || {
            open_member(&alone, 1, member_config(1, GROUP)).expect("CONTROL: the group alone")
        });
        assert_eq!(network.joins_of(1), 1, "CONTROL: the group alone is joined");
        drop(held);
        let beside = |tune: fn(&mut crate::tests::Stated)| {
            let mut config = member_config(2, GROUP);
            tune(&mut config);
            open_member(&network, 2, config).err()
        };
        let refused = Some(OpenError::Group(EndpointRefusal::new(
            EndpointAt::Group(0),
            Refusal::GroupBesideLinks,
        )));
        assert_eq!(
            beside(|config| config.set_dial(vec!["tcp/127.0.0.1:7447".to_owned()])),
            refused,
            "a group beside an endpoint to dial"
        );
        assert_eq!(
            beside(|config| config.set_listen(vec!["tcp/127.0.0.1:0".to_owned()])),
            refused,
            "a group beside an endpoint to listen on"
        );
        assert_eq!(
            network.joins_of(2),
            0,
            "no refused member's stack was asked"
        );
    }

    /// A session whose one group its stack will not join is refused by the group's row, and the
    /// refused join leaves the stack holding no link of it, so the same member opens again over
    /// the same stack and joins. The CONTROL is that open. Turned red by an open that answers
    /// with the session up and no group, or by a refused join that leaves its link with the stack
    /// (`Groups::join_groups`).
    #[cfg(not(feature = "multicast-beside-unicast"))]
    #[test]
    fn a_refused_join_leaves_no_carrier() {
        use crate::{EndpointAt, OpenError};

        let network = Arc::new(Network::default());
        let refused = open_member(&network, 1, member_config(1, "udp/239.0.0.9:7447")).err();
        assert!(
            matches!(
                &refused,
                Some(OpenError::Group(refusal)) if refusal.endpoint == EndpointAt::Group(0)
            ),
            "refused by the group's row: {refused:?}"
        );
        assert!(
            network.joined.lock().unwrap().is_empty(),
            "the refused join holds no link of the stack's"
        );
        let held = open_member(&network, 1, member_config(1, GROUP))
            .expect("CONTROL: the same member joins the group the stack serves");
        assert_eq!(network.joins_of(1), 1);
        drop(held);
    }

    /// Without `multicast-beside-unicast` a face attached to a session whose transport is its group
    /// is refused, naming the endpoint as one named apart, and the group stays the session's one
    /// face. Turned red by an attach that dials beside the group.
    #[cfg(all(feature = "listen", not(feature = "multicast-beside-unicast")))]
    #[test]
    fn a_face_attached_beside_a_sessions_group_is_refused() {
        use crate::{EndpointAt, EndpointRefusal, OpenError, Refusal};

        let network = Arc::new(Network::default());
        let opened = Arc::clone(&network);
        let member = OwnThread::open(move || {
            open_member(&opened, 1, member_config(1, GROUP)).expect("the member joins")
        });
        assert_eq!(
            member.call(|engine| engine.attach_face("tcp/127.0.0.1:7447").err()),
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Named,
                Refusal::GroupBesideLinks,
            )))
        );
        assert_eq!(network.joins_of(1), 1, "the group is joined once");
    }

    /// A group's session lies in the row of the group's place in the read slots' table, the place
    /// its tables hold in the registry, and a join again builds the session in that same row:
    /// the member steps the group from there, so the members learn each other before and after
    /// the loss. Without `multicast-beside-unicast` the group is the session's transport and its
    /// place is the first past the dial role's. Turned red by a session kept apart from the face
    /// table's rows (no row holds it), by one built in another row than its place's, by a join
    /// again that moves it, or by the transport's group placed elsewhere (`GROUP_PLACE`).
    #[test]
    fn a_groups_session_lies_in_the_row_of_its_place() {
        let network = Arc::new(Network::default());
        let member = |id: u8| {
            let network = Arc::clone(&network);
            OwnThread::open(move || {
                let config = member_config(id, GROUP).with(|config| CoopConfig {
                    limits: crate::tests::rejoined_after(100),
                    ..config
                });
                open_member(&network, id, config).expect("the member joins")
            })
        };
        let first = member(1);
        let second = member(2);
        eventually("each member to list the other", || {
            first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
                && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
        });
        let (rows, places) = second.call(|engine| engine.group_rows_and_places());
        assert_eq!(places.len(), 1, "CONTROL: the member joined one group");
        assert!(
            places[0] > 0,
            "CONTROL: the dial role's place is not the group's"
        );
        assert_eq!(rows, places, "the group's session lies in its place's row");
        // The group is the session's transport, its face at the first place past the dial role's.
        #[cfg(not(feature = "multicast-beside-unicast"))]
        assert_eq!(places, [1], "the transport's group at its fixed place");

        network.cut(2);
        eventually(
            "the second member's stack to be asked to join again",
            || network.joins_of(2) == 2,
        );
        eventually("each member to list the other again", || {
            first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
                && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
        });
        assert_eq!(
            second.call(|engine| engine.group_rows_and_places()),
            (rows.clone(), rows),
            "the join again built its session in the same row"
        );
    }
}
