// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over the program's transport, each stepped by its read task, as an ABI's session
//! is: a program of the test's own carries each stream one session dials to the other's listener,
//! handing in on one side what the other sent, as a program hands its links in.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_posix::host;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::locality::Locality;
use wz_session_core::program_storage::Loose;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{app_links, client_config, config_zid, AppLinks};
use crate::{CoopConfig, EngineHold, Session};

type Engine = Session<AppLinks, host::Clock>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The locator the listener listens on and the dialler dials: the program's, which no socket of
/// the host's serves.
const AT: &str = "tcp/192.0.2.9:7447";

/// Which session's transport an end of the program serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Listener,
    Dialler,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Listener => Self::Dialler,
            Self::Dialler => Self::Listener,
        }
    }
}

/// The program between the two sessions: each one's transport, the listener's port, and the link
/// on the other side each stream link carries its bytes to. A group a session joins is joined at
/// once and joined by no other member, so what is sent on it goes nowhere.
#[derive(Default)]
struct Bridge {
    /// The listener's transport, while it stands: its port's drop empties this.
    listener: Mutex<Option<Loose<AppTransport>>>,
    /// The dialler's, as the listener's.
    dialler: Mutex<Option<Loose<AppTransport>>>,
    port: Mutex<Option<LinkHandle>>,
    peers: Mutex<HashMap<(Side, LinkHandle), LinkHandle>>,
    /// Each group link a session joined, by the session's side.
    groups: Mutex<Vec<(Side, LinkHandle)>>,
    /// What the test asks at each write of a stream link of a side, before its bytes are handed
    /// on, and the side.
    watch: Mutex<Option<Watch>>,
}

/// A side whose stream writes the test watches, and what it asks at each.
type Watch = (Side, Box<dyn Fn() + Send>);

impl Bridge {
    /// The transport of the session on `side`, while it lasts.
    fn transport(&self, side: Side) -> Option<TransportHold> {
        let held = self.slot(side).lock().unwrap();
        // SAFETY: a side's slot names its transport while its storage stands (`End`'s drop
        // empties it), and the slot's lock is held until the hold is made.
        (*held).and_then(|loose| unsafe { loose.hold() })
    }

    /// Where the transport of the session on `side` is named.
    fn slot(&self, side: Side) -> &Mutex<Option<Loose<AppTransport>>> {
        match side {
            Side::Listener => &self.listener,
            Side::Dialler => &self.dialler,
        }
    }

    /// The link on the other side that `link` of `side` carries its bytes to.
    fn peer(&self, side: Side, link: LinkHandle) -> Option<LinkHandle> {
        self.peers.lock().unwrap().get(&(side, link)).copied()
    }

    /// Ask `watch` at each write of a stream link of `side` from now on, until
    /// [`Self::unwatch`].
    #[cfg(all(feature = "group", feature = "transport-shm"))]
    fn watch(&self, side: Side, watch: impl Fn() + Send + 'static) {
        *self.watch.lock().unwrap() = Some((side, Box::new(watch)));
    }

    /// Ask nothing at the writes [`Self::watch`] asked at.
    #[cfg(all(feature = "group", feature = "transport-shm"))]
    fn unwatch(&self) {
        *self.watch.lock().unwrap() = None;
    }

    /// How many group links the session on `side` holds joined.
    #[cfg(all(feature = "group", feature = "transport-shm"))]
    fn groups_of(&self, side: Side) -> usize {
        self.groups
            .lock()
            .unwrap()
            .iter()
            .filter(|(joined, _)| *joined == side)
            .count()
    }
}

/// The program as one session's transport sees it.
struct End(Arc<Bridge>, Side);

impl Drop for End {
    fn drop(&mut self) {
        // The transport is going: its side names none after this, though a test failed under a
        // lock.
        *self
            .0
            .slot(self.1)
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl AppPort for End {
    // The listener's port is up at once; a dial is the listener's accept, up at once too.
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        let Self(bridge, side) = self;
        match (side, kind) {
            (Side::Listener, AppLinkKind::StreamListen) => {
                *bridge.port.lock().unwrap() = Some(link);
                ProgramOpen::Up
            }
            (Side::Dialler, AppLinkKind::StreamDial) => {
                let port = *bridge.port.lock().unwrap();
                let (Some(port), Some(listener)) = (port, bridge.transport(Side::Listener)) else {
                    return ProgramOpen::Refused;
                };
                let Ok(accepted) = listener.accepted(port, "tcp/198.51.100.3:50000") else {
                    return ProgramOpen::Refused;
                };
                let mut peers = bridge.peers.lock().unwrap();
                peers.insert((Side::Dialler, link), accepted);
                peers.insert((Side::Listener, accepted), link);
                ProgramOpen::Up
            }
            (_, AppLinkKind::Group) => {
                bridge.groups.lock().unwrap().push((*side, link));
                ProgramOpen::Up
            }
            _ => ProgramOpen::Refused,
        }
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let Self(bridge, side) = self;
        if bridge.groups.lock().unwrap().contains(&(*side, link)) {
            return ProgramSend::Wrote(bytes.len());
        }
        if let Some((watched, watch)) = bridge.watch.lock().unwrap().as_ref() {
            if watched == side {
                watch();
            }
        }
        let (Some(peer), Some(other)) = (bridge.peer(*side, link), bridge.transport(side.other()))
        else {
            return ProgramSend::Closed;
        };
        match other.received(peer, bytes, None) {
            Ok(()) => ProgramSend::Wrote(bytes.len()),
            Err(_) => ProgramSend::Failed,
        }
    }

    fn close(&self, link: LinkHandle) {
        let Self(bridge, side) = self;
        bridge
            .groups
            .lock()
            .unwrap()
            .retain(|joined| *joined != (*side, link));
        let peer = bridge.peers.lock().unwrap().remove(&(*side, link));
        if let (Some(peer), Some(other)) = (peer, bridge.transport(side.other())) {
            let _ = other.event(peer, ProgramEvent::Closed);
        }
    }
}

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// A session on `side` of `bridge` opened with `config`, its transport the bridge's, and the
/// transport, which the session's links hold.
fn open_on(
    bridge: &Arc<Bridge>,
    side: Side,
    config: crate::tests::Stated,
) -> (Stepped, TransportHold) {
    let policy = crate::engine::resolve_policy(&config);
    let transport = AppTransport::over_port(
        AppLinkTable::new(),
        End(Arc::clone(bridge), side),
        Some(crate::calling_thread),
    );
    let held = bridge
        .slot(side)
        .lock()
        .unwrap()
        .replace(TransportHold::loose(&transport));
    assert!(held.is_none(), "one session a side");
    let links =
        app_links(SessionTransport::new(transport.clone(), &config.limits)).waited_by_owner();
    let engine = Session::open_stated_under(links, host::Clock, host::Entropy, config, policy)
        .expect("the session opens over the program's transport");
    (Stepped::new(engine), transport)
}

/// A listener of the program's transport waits for input past a look between the puts of a client:
/// its port is asked for a stream once a wait finds the program's accept, which wakes the wait,
/// so it owes the session no look at each step. CONTROL: each put was heard. Turned red by a
/// listener of the program's asked at every step (`AppListener::asked_when_ready` false),
/// which bounds every read's wait at a look.
#[test]
fn an_app_listener_s_read_waits_past_a_look_between_puts() {
    const KEY: &str = "demo/app/kept";
    let bridge = Arc::new(Bridge::default());
    let (listener, _listening) = open_on(
        &bridge,
        Side::Listener,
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
            .listen(vec![AT.to_owned()]),
    );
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
    let (dialler, _dialling) = open_on(
        &bridge,
        Side::Dialler,
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![AT.to_owned()]),
    );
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
    drop(dialler);
    drop(listener);
}

/// A session that joins a group beside its links (`multicast-beside-unicast`), over the program's
/// transport: the group is one no other member joins, so its legs reach no peer.
#[cfg(all(
    feature = "group",
    feature = "multicast-beside-unicast",
    feature = "transport-shm"
))]
mod beside_a_group {
    use wz_session_core::driver_loop::RX_LENT_ONLY;
    use wz_shm_host::shm_buffer::{reference_state, IssuedBuffer, ReferenceState};

    use super::*;
    use crate::tests::group_stack::{member_config, GROUP};
    use crate::SessionShm;

    /// The bytes the publisher writes into the buffer it puts.
    const IN_BUFFER: &[u8] = b"beside a group";

    /// What the reader keeps of each payload it is handed: its bytes, and whether they lie in
    /// shared memory.
    type Kept = Arc<Mutex<Vec<(Vec<u8>, bool)>>>;

    /// A buffer its owner gave up, put by a session that joins a group that is not one of shared
    /// memory beside its links, to a peer that reads shared memory, is held by that peer alone at
    /// each write of the put: the put counts the group's leg only where the group's row says it
    /// sends the descriptor, so the group's leg, which sends the bytes, leaves no reference of the
    /// plan behind while the reader may read the buffer. The CONTROL is that the publisher joined
    /// its group and the reader is sent the buffer as its descriptor: it is handed shared memory, or,
    /// where the build's receive hands on only what it can lend (`RX_LENT_ONLY`), it is handed
    /// nothing and counts the descriptor refused. Turned red by a count of every group the session
    /// joined (the header then counts a reference for the group's leg until the put returns).
    #[test]
    fn a_buffer_given_up_beside_a_group_not_of_shared_memory_is_held_by_its_reader_alone() {
        let bridge = Arc::new(Bridge::default());
        let (publisher, _listening) = open_on(
            &bridge,
            Side::Listener,
            member_config(0xa1, GROUP)
                .with(|config| CoopConfig {
                    shared_memory: Some(SessionShm::of_process()),
                    lease_ms: 60_000,
                    ..config
                })
                .listen(vec![AT.to_owned()]),
        );
        let (reader, _dialling) = open_on(
            &bridge,
            Side::Dialler,
            client_config()
                .with(|config| CoopConfig {
                    shared_memory: Some(SessionShm::of_process()),
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![AT.to_owned()]),
        );
        let kept: Kept = Arc::default();
        let into = Arc::clone(&kept);
        reader
            .declare_entity_on_wire(
                "shm/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let shm = sample
                            .payload_shared_owned()
                            .is_some_and(|shared| shared.shm_chunk().is_some());
                        into.lock().unwrap().push((sample.payload.to_vec(), shm));
                    }),
                ),
            )
            .expect("the reader declares the subscriber");
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        // The reader's subscriber reaches the publisher before the buffer is put: one put before
        // is not routed.
        let stalled = Instant::now() + STALL;
        while kept.lock().unwrap().is_empty() {
            assert!(Instant::now() < stalled, "STALL: no put reached the reader");
            publisher
                .publish_on_wire_all("shm/warm", &WireKey::literal(), b"warm", &remote)
                .expect("a put the link carries");
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut issued = IssuedBuffer::alloc(IN_BUFFER.len()).expect("the host gives a buffer");
        issued.write(IN_BUFFER);
        let descriptor = issued.descriptor();
        let seen: Arc<Mutex<Vec<Option<ReferenceState>>>> = Arc::default();
        let record = Arc::clone(&seen);
        bridge.watch(Side::Listener, move || {
            record.lock().unwrap().push(reference_state(&descriptor));
        });
        publisher
            .publish_shm_on_wire_all(
                "shm/rig",
                &WireKey::literal(),
                IssuedBuffer::into_send_handle(Arc::new(issued)),
                &remote,
            )
            .expect("the publisher puts the buffer");
        bridge.unwatch();
        let seen = std::mem::take(&mut *seen.lock().unwrap());
        assert!(
            !seen.is_empty()
                && seen
                    .iter()
                    .all(|state| *state == Some(ReferenceState::Held(1))),
            "the header at each write of the put: {seen:?}"
        );
        let refused = || RX_LENT_ONLY && reader.in_place_fallbacks().sliced > 0;
        let stalled = Instant::now() + STALL;
        let handed = loop {
            let handed: Vec<bool> = kept
                .lock()
                .unwrap()
                .iter()
                .filter(|(bytes, _)| bytes.as_slice() == IN_BUFFER)
                .map(|(_, shm)| *shm)
                .collect();
            if !handed.is_empty() || refused() {
                break handed;
            }
            assert!(
                Instant::now() < stalled,
                "STALL: the buffer did not reach the reader"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            (handed, bridge.groups_of(Side::Listener)),
            (if RX_LENT_ONLY { vec![] } else { vec![true] }, 1),
            "CONTROL: the reader was sent the buffer's descriptor, the publisher its one group"
        );
        drop(reader);
        drop(publisher);
    }
}

/// A put kept for a session's groups (`prepared-group-puts`) on a session that joins a group beside
/// its links: kept while no link is up, and no put of a peer's once one is.
#[cfg(all(
    feature = "group",
    feature = "multicast-beside-unicast",
    feature = "prepared-group-puts",
    wz_prepared_puts
))]
mod puts_beside_a_group {
    use wz_capi_port::{FilterPlane, FilteredPut, FilteredWrite};
    use wz_session_core::qos::CongestionControl;

    use super::*;
    use crate::tests::group_stack::{member_config, GROUP};
    use crate::tests::DoorPut;

    const KEY: &str = "demo/app/beside";

    /// A publisher that joins a group and listens for peers sends its bare puts after the first as
    /// the first one's take prepared them while no peer is up, and each put after a peer came up
    /// is taken by a take and heard by that peer. CONTROL: the first plain put is sent. Turned red
    /// by a build that keeps no put where a group lies beside links under one send lock
    /// (`build.rs`, `wz_prepared_group_puts`), by a kept put sent to the groups alone with a peer
    /// up, or by one kept by a take that found a peer up (`Session::put_on_faces`).
    #[test]
    fn a_put_is_kept_for_the_groups_while_no_peer_is_up_and_every_put_after_reaches_the_peer() {
        let bridge = Arc::new(Bridge::default());
        let (publisher, _listening) = open_on(
            &bridge,
            Side::Listener,
            member_config(0xa1, GROUP)
                .with(|config| CoopConfig {
                    lease_ms: 60_000,
                    ..config
                })
                .listen(vec![AT.to_owned()]),
        );
        let filter = publisher
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        // The puts wait for the send lock, which a step of the read task holds as it beacons: one
        // that may be dropped is dropped behind it.
        let params = PublishOptions::put()
            .with_congestion_control(CongestionControl::Block)
            .plain_put_params()
            .expect("a plain put");
        let facts = crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
            &params,
        ));
        let bare = || FilteredWrite::Bare(facts, wz_session_core::publish_options::WriteOwn::NONE);
        assert_eq!(
            publisher.put_plain_filtered(filter, b"control", &params),
            FilteredPut::Sent(Ok(0)),
            "CONTROL: the first plain put is sent"
        );
        publisher.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                WireKey::literal().declared(),
            )),
        );
        let prepared = || publisher.takes.prepared.load(Ordering::SeqCst);
        let put = || publisher.put_as_door(filter, b"v", bare());
        let ready = prepared();
        for _ in 0..4 {
            assert_eq!(put(), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            prepared() - ready,
            3,
            "with no peer up, each bare put after the first is sent as kept"
        );

        let (reader, _dialling) = open_on(
            &bridge,
            Side::Dialler,
            client_config()
                .with(|config| CoopConfig {
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![AT.to_owned()]),
        );
        let heard = Arc::new(AtomicUsize::new(0));
        let count = heard.clone();
        reader
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        count.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the reader declares the subscriber");
        // The reader's subscriber reaches the publisher before the puts counted below.
        let stalled = Instant::now() + STALL;
        while heard.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < stalled, "STALL: no put reached the peer");
            assert_eq!(put(), FilteredPut::Sent(Ok(0)));
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
        let (ready, before) = (prepared(), heard.load(Ordering::SeqCst));
        for _ in 0..4 {
            assert_eq!(put(), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(prepared(), ready, "no put is sent as kept for the groups");
        let stalled = Instant::now() + STALL;
        while heard.load(Ordering::SeqCst) < before + 4 {
            assert!(
                Instant::now() < stalled,
                "STALL: a put after the peer came up did not reach it"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(reader);
        drop(publisher);
    }

    /// What meets a retried put in the first of its pauses, where its peer's link took nothing on the
    /// pass before.
    #[cfg(feature = "admission-retry")]
    #[derive(Clone, Copy, Debug)]
    enum InThePause {
        /// Nothing: the link takes nothing more.
        Nothing,
        /// A turn of the session's own, which finds the link full as the put did.
        OwnTurn,
        /// The peer, which reads again.
        PeerReads,
    }

    /// A put that states an admission retry, with a peer up beside the group whose link takes
    /// nothing more, is sent to the group once, on its first pass, while every further pass offers
    /// it to the peer alone, and succeeds: past as many pauses as the retry states where the link
    /// stays full, a turn of the session made in one or not, and past the one pause in which the
    /// peer read again, which hears the put once. Each is set inside the pause, in the simulated
    /// world, so which pass finds room is the test's to say. CONTROL: a put made while the link
    /// takes them pauses for nothing. Turned red by a retry that sends the groups the put on each
    /// pass, or on none (`Session::retry_on_links`).
    #[cfg(feature = "admission-retry")]
    #[test]
    fn a_put_that_states_a_retry_goes_to_the_group_on_its_first_pass_alone() {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};

        use crate::tests::sim::{each_seed, room_again, Sim, SESSION_HOST};
        use crate::tests::world_group::{open_member_under, GROUP_AT};
        use crate::tests::CatchAll;
        use wz_session_core::admission_retry::AdmissionRetry;
        use wz_session_core::policy::PublisherAdmissionRetry;
        use wz_session_core::qos::Priority;
        use wz_session_core::session_init_params::TxQueueConf;

        const RETRY: AdmissionRetry = AdmissionRetry {
            attempts: core::num::NonZeroU32::new(3).unwrap(),
            delay_us: 1_000,
        };
        /// What each put carries: less than one datagram of the group holds, so the group is sent
        /// a put as one.
        static PAYLOAD: [u8; 1_000] = [b'r'; 1_000];
        /// The most puts made before one finds the peer's link full: past the frame its stream
        /// owes and the two batches of the lane behind it.
        const FILL_AT_MOST: usize = 256;

        let port = SocketAddr::new(SESSION_HOST, 7447);
        let peer_host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        for (meets, pauses_made) in [
            (InThePause::Nothing, RETRY.attempts.get() as usize),
            (InThePause::OwnTurn, RETRY.attempts.get() as usize),
            (InThePause::PeerReads, 1),
        ] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let publisher = open_member_under(
                    &sim,
                    SESSION_HOST,
                    0xa1,
                    |config| {
                        config.lease_ms = 60_000;
                        config.tx_queue = TxQueueConf {
                            sizes: [2; Priority::NUM],
                            ..client_config().tx_queue
                        };
                        config.groups[0].profile.join_interval_ms = 600_000;
                        config.groups[0].profile.lease_ms = 1_800_000;
                        config.set_listen(vec![format!("tcp/{port}")]);
                    },
                    |policy| {
                        policy
                            .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                            .expect("a build carrying admission-retry admits it on");
                    },
                );
                let peer = sim.tcp_stand_in_dialling_with(
                    peer_host,
                    port,
                    0xc1,
                    WhatAmI::Client,
                    CatchAll::Held,
                );
                sim.reads_until(&publisher, "the peer to come up", || {
                    publisher.faces_up() == 1 && peer.established()
                });
                sim.rest(&publisher);
                let retried = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block)
                    .with_admission_retry(RETRY);
                let pushes = || peer.seen(|seen| seen.pushes);
                // One put: its pauses, and the group's datagrams of it.
                let put = || {
                    let pauses = || publisher.takes.retry_pauses.load(Ordering::Relaxed);
                    let (sent, paused) = (sim.sent_to_group(GROUP_AT), pauses());
                    let answer =
                        publisher.publish_on_wire_all(KEY, &WireKey::literal(), &PAYLOAD, &retried);
                    assert_eq!(answer, Ok(0), "{meets:?}: the put succeeds, seed {seed:#x}");
                    (pauses() - paused, sim.sent_to_group(GROUP_AT) - sent)
                };
                assert_eq!(put(), (0, 1), "CONTROL: both take a put, seed {seed:#x}");
                sim.rest(&publisher);
                assert_eq!(pushes(), 1, "CONTROL: the peer hears it, seed {seed:#x}");

                let peer_at = sim
                    .dialled_from(peer_host, port)
                    .expect("CONTROL: the peer dialled the session");
                sim.withhold_room(peer_at);
                let own = publisher.clone();
                sim.beside_a_retry_pause(move || match meets {
                    InThePause::Nothing => {}
                    InThePause::OwnTurn => {
                        SessionDrive::step_once(&*own, 0)
                            .expect("a session without its read task steps");
                    }
                    InThePause::PeerReads => room_again(peer_at),
                });
                let (before, found_full) = (0..FILL_AT_MOST)
                    .map(|before| (before, put()))
                    .find(|(_, (paused, _))| *paused > 0)
                    .expect("CONTROL: a put finds the peer's link full");
                assert_eq!(
                    found_full,
                    (pauses_made, 1),
                    "{meets:?}: its pauses, and the group's one write, seed {seed:#x}"
                );
                sim.give_room(peer_at);
                sim.rest(&publisher);
                let taken = usize::from(matches!(meets, InThePause::PeerReads));
                assert_eq!(
                    pushes(),
                    1 + before + taken,
                    "{meets:?}: the peer heard each put its link took, once, seed {seed:#x}"
                );
                SessionDrive::close(&*publisher);
            });
        }
    }
}
